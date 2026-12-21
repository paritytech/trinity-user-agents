package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.parity.truapi.ChatHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import kotlinx.coroutines.flow.firstOrNull
import uniffi.truapi.ChatBotRegistrationStatus
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.ChatRoom
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatRoomRegistrationStatus
import uniffi.truapi.HostRejection
import uniffi.truapi.ImageSource
import uniffi.truapi.ProductId

class ProductChatHostBridge(
    private val productId: ProductId,
    private val chatMessaging: ProductChatMessaging,
) : ChatHostBridge {
    override suspend fun createRoom(roomId: String, name: String, icon: ImageSource?, config: ChatRoomConfig): ChatRoomRegistrationStatus =
        throw HostRejection.Rejected("product room writes go through the chat store")

    override suspend fun registerBot(botId: String, name: String, icon: String): ChatBotRegistrationStatus =
        throw HostRejection.Rejected("this host has no bot registry")

    override suspend fun postMessage(roomId: String, content: ChatMessageContent, alt: String?): String =
        throw HostRejection.Rejected("product room writes go through the chat store")

    override suspend fun setRoomFooter(roomId: String, footer: ChatRoomFooter) {
        throw HostRejection.Rejected("product room writes go through the chat store")
    }

    override suspend fun listRooms(): List<ChatRoom> =
        chatMessaging.subscribeChatRooms().firstOrNull()?.map { it.toCoreChatRoom() } ?: emptyList()
}
