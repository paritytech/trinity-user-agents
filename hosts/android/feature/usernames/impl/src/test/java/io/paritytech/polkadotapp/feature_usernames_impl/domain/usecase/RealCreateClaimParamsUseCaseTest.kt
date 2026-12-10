package io.paritytech.polkadotapp.feature_usernames_impl.domain.usecase

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkStatic
import io.novasama.substrate_sdk_android.encrypt.SignatureWrapper
import io.novasama.substrate_sdk_android.runtime.RuntimeSnapshot
import io.novasama.substrate_sdk_android.runtime.metadata.module.Constant
import io.novasama.substrate_sdk_android.runtime.metadata.module.Module
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.runtime.RuntimeProvider
import io.paritytech.polkadotapp.chains.util.Modules
import io.paritytech.polkadotapp.common.domain.model.CurrentTimeContext
import io.paritytech.polkadotapp.common.domain.model.X25519KeyPair
import io.paritytech.polkadotapp.common.domain.model.X25519PrivateKey
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.sign.AccountBytesSigner
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.BandersnatchSecretsStorage
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.getMemberKey
import io.paritytech.polkadotapp.feature_account_api.domain.model.MetaAccount
import io.paritytech.polkadotapp.feature_account_api.domain.usecase.SharedSecretDerivationUseCase
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import io.paritytech.polkadotapp.feature_usernames_impl.domain.UsernamesChainProvider
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import kotlin.time.Instant

class RealCreateClaimParamsUseCaseTest {
    private val peopleContext = ByteArray(32) { 1 }
    private val assetHubContext = ByteArray(32) { 2 }
    private val dotNsPayload = byteArrayOf(9, 9, 9)

    private val chainRegistry = mockk<ChainRegistry>()
    private val signer = mockk<AccountBytesSigner>()
    private val bandersnatchSecretsStorage = mockk<BandersnatchSecretsStorage>()

    private lateinit var useCase: RealCreateClaimParamsUseCase

    @Before
    fun setUp() {
        every { chainRegistry.knownChains } returns KnownChains(people = PEOPLE, assetHub = ASSET_HUB, bulletIn = "bulletin", hydration = null)

        val wallet = mockk<MetaAccount>()
        every { wallet.id } returns 1L
        every { wallet.accountIdIn(any()) } returns ByteArray(32) { 3 }.toDataByteArray()
        every { wallet.addressIn(any()) } returns "address"
        val accountRepository = mockk<AccountRepository>()
        coEvery { accountRepository.getWalletAccount() } returns wallet

        mockkStatic("io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.BandersnatchSecretsStorageKt")
        coEvery { bandersnatchSecretsStorage.getMemberKey(any()) } returns ByteArray(32) { 4 }.toDataByteArray()

        val chainProvider = mockk<UsernamesChainProvider>()
        every { chainProvider.chainId } returns ASSET_HUB
        coEvery { chainProvider.chain() } returns mockk()

        val keyBytes = ByteArray(X25519PublicKey.SIZE_BYTES) { 5 }.toDataByteArray()
        val sharedSecretDerivation = mockk<SharedSecretDerivationUseCase>()
        coEvery { sharedSecretDerivation.deriveForDomain(any()) } returns
            X25519KeyPair(X25519PrivateKey.fromBytes(keyBytes).getOrThrow(), X25519PublicKey.fromBytes(keyBytes).getOrThrow())

        val currentTime = mockk<CurrentTimeContext>()
        every { currentTime.currentTime() } returns Instant.fromEpochSeconds(0)

        val dotNsGateway = mockk<DotNsGatewayRepository>()
        every { dotNsGateway.reservationSigningPayload(any(), any(), any(), any(), any(), any()) } returns dotNsPayload

        val signature = mockk<SignatureWrapper>()
        every { signature.signature } returns ByteArray(64)
        coEvery { signer.signRawBytesByWallet(any(), any(), any()) } returns Result.success(signature)
        coEvery { signer.signWithBandersnatchByWallet(any(), any()) } returns Result.success(ByteArray(64))

        useCase = RealCreateClaimParamsUseCase(
            chainProvider,
            signer,
            accountRepository,
            sharedSecretDerivation,
            bandersnatchSecretsStorage,
            currentTime,
            dotNsGateway,
            chainRegistry
        )
    }

    @Test
    fun `prefixes each wallet signature with the signing context of the pallet that verifies it`() = runBlocking<Unit> {
        stubContext(PEOPLE, Modules.PEOPLE_LITE, peopleContext)
        stubContext(ASSET_HUB, Modules.DOTNS_GATEWAY, assetHubContext)

        assertTrue(useCase(USERNAME, ATTESTER, "").isSuccess)

        coVerify(exactly = 2) { signer.signRawBytesByWallet(match { it.startsWith(peopleContext) }, ASSET_HUB, any()) }
        coVerify(exactly = 1) { signer.signRawBytesByWallet(assetHubContext + dotNsPayload, ASSET_HUB, any()) }
        coVerify(exactly = 1) { signer.signWithBandersnatchByWallet(match { !it.startsWith(peopleContext) }, any()) }
    }

    @Test
    fun `signs the bare message when the runtime has no signing context`() = runBlocking<Unit> {
        stubContext(PEOPLE, Modules.PEOPLE_LITE, null)
        stubContext(ASSET_HUB, Modules.DOTNS_GATEWAY, null)

        assertTrue(useCase(USERNAME, ATTESTER, "").isSuccess)

        coVerify(exactly = 1) { signer.signRawBytesByWallet(dotNsPayload, ASSET_HUB, any()) }
    }

    @Test
    fun `ignores a signing context that is not 32 bytes`() = runBlocking<Unit> {
        stubContext(PEOPLE, Modules.PEOPLE_LITE, peopleContext)
        stubContext(ASSET_HUB, Modules.DOTNS_GATEWAY, ByteArray(33) { 2 })

        assertTrue(useCase(USERNAME, ATTESTER, "").isSuccess)

        coVerify(exactly = 1) { signer.signRawBytesByWallet(dotNsPayload, ASSET_HUB, any()) }
    }

    private fun stubContext(chainId: String, pallet: String, value: ByteArray?) {
        val module = mockk<Module>()
        every { module.constants } returns value?.let { bytes ->
            val constant = mockk<Constant>()
            every { constant.value } returns bytes
            mapOf("SigningContext" to constant)
        }.orEmpty()

        val runtime = mockk<RuntimeSnapshot>()
        every { runtime.metadata.modules } returns mapOf(pallet to module)
        val provider = mockk<RuntimeProvider>()
        coEvery { provider.get() } returns runtime
        coEvery { chainRegistry.getRuntimeProvider(chainId) } returns provider
    }

    private fun ByteArray.startsWith(prefix: ByteArray) = size >= prefix.size && copyOfRange(0, prefix.size).contentEquals(prefix)

    private companion object {
        const val PEOPLE = "people"
        const val ASSET_HUB = "asset-hub"
        const val ATTESTER = "0x0101010101010101010101010101010101010101010101010101010101010101"
        val USERNAME = Username.fromParts("alice", null)
    }
}
