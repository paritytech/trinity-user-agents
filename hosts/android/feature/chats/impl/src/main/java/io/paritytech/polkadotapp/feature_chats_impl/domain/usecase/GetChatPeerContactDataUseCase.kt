package io.paritytech.polkadotapp.feature_chats_impl.domain.usecase

import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.x25519OrNull
import io.paritytech.polkadotapp.common.utils.mapValuesNotNull
import io.paritytech.polkadotapp.common.utils.requireNotNull
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatPeerContactData
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_dotns_gateway_api.domain.model.DotNsAccountNames
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.preferredUsername
import javax.inject.Inject

interface GetChatPeerContactDataUseCase {
    suspend fun getPeer(accountId: AccountId): Result<ChatPeerContactData?>

    suspend fun getPeers(accountIds: Collection<AccountId>): Result<Map<AccountId, ChatPeerContactData>>
}

suspend fun GetChatPeerContactDataUseCase.requirePeer(accountId: AccountId): Result<ChatPeerContactData> {
    return getPeer(accountId).requireNotNull {
        IllegalStateException("Expected a username and an X25519 lite chat key in DotNsGateway.AccountNames for 0x${accountId.value.toHexString()}, found none")
    }
}

class RealGetChatPeerContactDataUseCase @Inject constructor(
    private val dotNsGatewayRepository: DotNsGatewayRepository,
) : GetChatPeerContactDataUseCase {
    override suspend fun getPeer(accountId: AccountId): Result<ChatPeerContactData?> {
        return dotNsGatewayRepository.getAccountName(accountId)
            .map { names -> names?.toChatPeerContactData(accountId) }
    }

    override suspend fun getPeers(accountIds: Collection<AccountId>): Result<Map<AccountId, ChatPeerContactData>> {
        return dotNsGatewayRepository.getAccountNames(accountIds).map { namesByAccount ->
            namesByAccount.mapValuesNotNull { (accountId, names) -> names.toChatPeerContactData(accountId) }
        }
    }

    private fun DotNsAccountNames.toChatPeerContactData(accountId: AccountId): ChatPeerContactData? {
        val username = preferredUsername() ?: return null
        val chatKey = liteChatKey?.x25519OrNull() ?: return null

        return ChatPeerContactData(accountId = accountId, username = username, chatKey = chatKey)
    }
}
