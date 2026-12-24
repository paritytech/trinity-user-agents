package io.paritytech.polkadotapp.feature_usernames_impl.domain.usecase

import io.paritytech.polkadotapp.chains.util.signing.MessageSigningContext
import io.paritytech.polkadotapp.common.domain.model.AccountEcdhKey
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.CurrentTimeContext
import io.paritytech.polkadotapp.common.domain.model.EncodedPublicKey
import io.paritytech.polkadotapp.common.domain.model.hexToDataByteArray
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.combineResults
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.scale.encodeOnChain
import io.paritytech.polkadotapp.common.utils.scale.toScale
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.sign.AccountBytesSigner
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.BandersnatchSecretsStorage
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.getMemberKey
import io.paritytech.polkadotapp.feature_account_api.domain.model.SharedSecretDerivationDomain
import io.paritytech.polkadotapp.feature_account_api.domain.usecase.SharedSecretDerivationUseCase
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import io.paritytech.polkadotapp.feature_usernames_impl.data.signing.AccountSigningContextRepository
import io.paritytech.polkadotapp.feature_usernames_impl.data.signing.ConsumerRegistrationFormat
import io.paritytech.polkadotapp.feature_usernames_impl.data.signing.ConsumerRegistrationFormatRepository
import io.paritytech.polkadotapp.feature_usernames_impl.data.signing.LiteConsumerRegistrationMessage
import io.paritytech.polkadotapp.feature_usernames_impl.data.signing.UsernameConsumerRegistrationMessage
import io.paritytech.polkadotapp.feature_usernames_impl.domain.UsernamesChainProvider
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.ClaimUsernameParams
import javax.inject.Inject

interface CreateClaimParamsUseCase {
    suspend operator fun invoke(username: Username, attester: String, preferredDigits: String): Result<ClaimUsernameParams>
}

class RealCreateClaimParamsUseCase @Inject constructor(
    private val usernamesChainProvider: UsernamesChainProvider,
    private val bytesSigner: AccountBytesSigner,
    private val accountRepository: AccountRepository,
    private val sharedSecretDerivationUseCase: SharedSecretDerivationUseCase,
    private val bandersnatchSecretsStorage: BandersnatchSecretsStorage,
    private val currentTimeContext: CurrentTimeContext,
    private val dotNsGatewayRepository: DotNsGatewayRepository,
    private val accountSigningContextRepository: AccountSigningContextRepository,
    private val consumerRegistrationFormatRepository: ConsumerRegistrationFormatRepository,
) : CreateClaimParamsUseCase {
    companion object {
        private const val MESSAGE_PREFIX = "pop:people-lite:register using"
    }

    override suspend fun invoke(username: Username, attester: String, preferredDigits: String): Result<ClaimUsernameParams> {
        val reservedUsername = username.base

        return accountSigningContextRepository.getContexts().flatMap { contexts ->
            val signedAt = currentTimeContext.currentTime().epochSeconds

            combineResults(
                getCandidateSignature(contexts.peopleLite),
                getResourcesSignature(username, attester, contexts.peopleLite),
                getMembershipSignature(),
                getDotNsSignature(username, attester, reservedUsername, signedAt, contexts.dotNsGateway),
                ::ClaimSignatures
            ).mapCatching { signatures ->
                ClaimUsernameParams(
                    username = username.getDisplayUsername(),
                    preferredDigits = preferredDigits,
                    ringVrfKey = getMemberKeyBytes(),
                    candidateAddress = getUserAddress(),
                    candidateSignature = signatures.candidate,
                    consumerSignature = signatures.consumer,
                    membershipSignature = signatures.membership,
                    identifierKey = getChatPublicKey(),
                    dotNsSignature = signatures.dotNs,
                    dotNsSignedAt = signedAt,
                    dotNsReservedUsername = reservedUsername
                )
            }
        }
    }

    private suspend fun getDotNsSignature(
        username: Username,
        attester: String,
        reservedUsername: String,
        signedAt: Long,
        signingContext: MessageSigningContext
    ): Result<ByteArray> {
        val payload = dotNsGatewayRepository.reservationSigningPayload(
            candidate = getAccountId(),
            attester = attester.hexToDataByteArray(),
            usernameBase = username.base,
            chatKey = getChatPublicKey(),
            reservedBaseLabel = reservedUsername,
            signedAt = signedAt
        )

        return bytesSigner.signRawBytesByWallet(payload, usernamesChainProvider.chainId, signingContext)
            .map { it.signature }
    }

    private suspend fun getAccountId(): AccountId {
        return accountRepository.getWalletAccount()
            .accountIdIn(usernamesChainProvider.chain())
    }

    private suspend fun getPublicKey(): ByteArray {
        return accountRepository.getWalletAccount()
            .accountIdIn(usernamesChainProvider.chain()).value
    }

    private suspend fun getUserAddress(): String {
        return accountRepository.getWalletAccount()
            .addressIn(usernamesChainProvider.chain())
    }

    private suspend fun getMemberKeyBytes(): ByteArray {
        return bandersnatchSecretsStorage.getMemberKey(accountRepository.getWalletAccount().id)
            .value
    }

    // RFC-0004: on-chain records keep the 65-byte slot, with a keypair-type marker in its first byte.
    private suspend fun getChatPublicKey(): EncodedPublicKey {
        val keypair = sharedSecretDerivationUseCase.deriveForDomain(SharedSecretDerivationDomain.CHAT)
        val scaleModel = AccountEcdhKey.X25519(keypair.publicKey).toScale()
        return scaleModel.encodeOnChain().toDataByteArray()
    }

    private suspend fun getMembershipSignature(): Result<ByteArray> {
        return bytesSigner.signWithBandersnatchByWallet(getLitePersonSignatureData(), MessageSigningContext.trustedContent())
    }

    private suspend fun getResourcesSignature(
        username: Username,
        attester: String,
        signingContext: MessageSigningContext
    ): Result<ByteArray> {
        return consumerRegistrationFormatRepository.getFormat().flatMap { format ->
            val payload = getConsumerRegistrationPayload(format, username, attester)

            bytesSigner.signRawBytesByWallet(payload, usernamesChainProvider.chainId, signingContext)
                .map { it.signature }
        }
    }

    private suspend fun getConsumerRegistrationPayload(
        format: ConsumerRegistrationFormat,
        username: Username,
        attester: String
    ): ByteArray {
        val account = getAccountId()
        val verifier = attester.hexToDataByteArray()
        val identifierKey = getChatPublicKey()

        return when (format) {
            ConsumerRegistrationFormat.WITH_USERNAME ->
                UsernameConsumerRegistrationMessage.signingPayload(account, verifier, identifierKey, username)

            ConsumerRegistrationFormat.WITHOUT_USERNAME ->
                LiteConsumerRegistrationMessage.signingPayload(account, verifier, identifierKey)
        }
    }

    private suspend fun getCandidateSignature(signingContext: MessageSigningContext): Result<ByteArray> {
        val data = getLitePersonSignatureData()
        return bytesSigner.signRawBytesByWallet(data, usernamesChainProvider.chainId, signingContext)
            .map { it.signature }
    }

    private suspend fun getLitePersonSignatureData() =
        MESSAGE_PREFIX.encodeToByteArray() + getPublicKey() + getMemberKeyBytes()
}

private class ClaimSignatures(
    val candidate: ByteArray,
    val consumer: ByteArray,
    val membership: ByteArray,
    val dotNs: ByteArray
)
