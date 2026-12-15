package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.parity.truapi.ChatHostBridge
import io.parity.truapi.HOST_DEFAULT_CHAT_ROOM_CONFIG
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomStatus
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomIconChange
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnknownChatRoomException
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnsupportedChatRoomConfigException
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductBotMessage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductRoomFooter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatIcon
import kotlinx.coroutines.flow.firstOrNull
import timber.log.Timber
import uniffi.truapi.ChatBotRegistrationStatus
import uniffi.truapi.ChatFeedApply
import uniffi.truapi.ChatFeedApplyOutcome
import uniffi.truapi.ChatFeedRead
import uniffi.truapi.ChatFeedRoomSnapshot
import uniffi.truapi.ChatIconChange
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.ChatRoom
import uniffi.truapi.ChatRoomChangeOutcome
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomConfigDecision
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatRoomMetadata
import uniffi.truapi.ChatRoomParticipation
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.ChatRoomRegistrationStatus
import uniffi.truapi.ChatRoomState
import uniffi.truapi.HostChatCreateRoomException
import uniffi.truapi.HostRejection
import uniffi.truapi.ImageSource
import uniffi.truapi.ProductId
import uniffi.truapi.chatRoomConfigDecision

/**
 * Answers the core's chat callbacks for one product against its chat binding. The core has checked
 * that the product hosts each room and screened every value; the empty-id checks keep a broken call
 * away from the chat store.
 */
class ProductChatHostBridge(
    private val productId: ProductId,
    private val chatMessaging: ProductChatMessaging,
) : ChatHostBridge {
    // The core's rules check what this host supports before they read the stored configuration, so the check runs
    // before the room exists and a refused room is never created. The room and its configuration then commit together.
    override suspend fun createRoom(
        roomId: String,
        name: String,
        icon: ImageSource?,
        config: ChatRoomConfig,
    ): ChatRoomRegistrationStatus {
        if (roomId.isEmpty()) throw HostRejection.Rejected("a chat room needs an id")
        if (config.isUnsupported()) throw HostChatCreateRoomException.UnsupportedConfig()
        val roomIcon = ProductChatIcon.fromCoreImage(icon)
        val room = ProductChatIdParameter(roomId)
        val created = chatMessaging.createRoom(CreateProductRoomRequest(room, name, roomIcon), config)
        if (created.exceptionOrNull() is UnsupportedChatRoomConfigException) throw HostChatCreateRoomException.UnsupportedConfig()
        return created.orReject().status.toCoreStatus()
    }

    override suspend fun registerBot(botId: String, name: String, icon: String): ChatBotRegistrationStatus =
        throw HostRejection.Rejected("this host has no bot registry")

    override suspend fun postMessage(roomId: String, content: ChatMessageContent, alt: String?): String {
        if (roomId.isEmpty()) throw HostRejection.Rejected("a chat message needs a room")
        val message = content.toProductBotMessage(alt)
            ?: throw HostRejection.Rejected(
                "this host cannot render a ${content.javaClass.simpleName} message",
            )
        return chatMessaging.sendMessage(ProductChatIdParameter(roomId), message).orReject()
    }

    override suspend fun setRoomFooter(roomId: String, footer: ChatRoomFooter) {
        if (roomId.isEmpty()) throw HostRejection.Rejected("a chat room needs an id")
        val roomFooter = when (footer) {
            ChatRoomFooter.TextInput -> ProductRoomFooter.TextInput
            ChatRoomFooter.Empty -> ProductRoomFooter.Empty
            is ChatRoomFooter.Card -> ProductRoomFooter.Card(footer.v1.messageType, footer.v1.payload.toDataByteArray())
        }
        chatMessaging.setRoomFooter(ProductChatIdParameter(roomId), roomFooter).orReject()
    }

    override suspend fun listRooms(): List<ChatRoom> =
        chatMessaging.subscribeChatRooms().firstOrNull()?.map { it.toCoreChatRoom() } ?: emptyList()

    // The core reads Unknown as a room that the product never created, so a room that is gone by the time its
    // declarations are read answers Unknown too, never an error. A bot room has no configuration to read.
    override suspend fun room(roomId: String): ChatRoomState {
        val room = listRooms().firstOrNull { it.roomId == roomId } ?: return ChatRoomState.Unknown
        if (room.participatingAs == ChatRoomParticipation.BOT) return ChatRoomState.Bot
        val declarations = chatMessaging.roomDeclarations(ProductChatIdParameter(roomId))
        if (declarations.exceptionOrNull() is UnknownChatRoomException) return ChatRoomState.Unknown
        val config = declarations.orReject()?.config ?: HOST_DEFAULT_CHAT_ROOM_CONFIG
        return ChatRoomState.Hosted(config)
    }

    override suspend fun setRoomMetadata(roomId: String, metadata: ChatRoomMetadata): ChatRoomChangeOutcome {
        val room = requireRoom(roomId)
        val iconChange = when (val icon = metadata.icon) {
            ChatIconChange.Keep -> null
            ChatIconChange.Remove -> RoomIconChange(null)
            is ChatIconChange.Set -> RoomIconChange(ProductChatIcon.fromCoreImage(icon.v1)?.value)
        }
        chatMessaging.setRoomMetadata(room, metadata.name, iconChange, metadata.toModel()).orReject()
        return ChatRoomChangeOutcome.APPLIED
    }

    override suspend fun setRoomPreview(roomId: String, preview: ChatRoomPreview): ChatRoomChangeOutcome {
        chatMessaging.setRoomPreview(requireRoom(roomId), preview).orReject()
        return ChatRoomChangeOutcome.APPLIED
    }

    override suspend fun deleteRoom(roomId: String): ChatRoomChangeOutcome {
        chatMessaging.deleteRoom(requireRoom(roomId)).orReject()
        return ChatRoomChangeOutcome.APPLIED
    }

    // The core decides each feed update: it reads the room here and asks for the write it decided.
    override val servesFeed: Boolean
        get() = true

    override suspend fun readFeed(roomId: String, read: ChatFeedRead): ChatFeedRoomSnapshot? =
        chatMessaging.readFeed(requireRoom(roomId), read).orReject()

    override suspend fun applyFeed(roomId: String, apply: ChatFeedApply): ChatFeedApplyOutcome =
        chatMessaging.applyFeed(requireRoom(roomId), apply).orReject()

    private fun requireRoom(roomId: String): ProductChatIdParameter {
        if (roomId.isEmpty()) throw HostRejection.Rejected("a chat room needs an id")
        return ProductChatIdParameter(roomId)
    }

    private fun ChatRoomConfig.isUnsupported(): Boolean =
        chatRoomConfigDecision(stored = null, requested = this, support = ProductRoomRules.support, layout = ProductRoomRules.layout) ==
            ChatRoomConfigDecision.Unsupported

    private fun <T> Result<T>.orReject(): T = getOrElse { failure ->
        when (failure) {
            is HostRejection -> throw failure
            is UnknownChatRoomException -> throw HostRejection.Rejected("no such chat room")
        }
        Timber.w(failure, "truapi.chat refused for %s", productId.value)
        throw HostRejection.Rejected(failure.message ?: failure.toString())
    }

    private fun ChatMessageContent.toProductBotMessage(alt: String?): ProductBotMessage? = when (this) {
        is ChatMessageContent.Text -> ProductBotMessage.Text(text)
        is ChatMessageContent.Custom -> ProductBotMessage.Custom(v1.messageType, v1.payload.toDataByteArray(), alt)
        is ChatMessageContent.RichText,
        is ChatMessageContent.Actions,
        is ChatMessageContent.File,
        is ChatMessageContent.Reaction,
        is ChatMessageContent.ReactionRemoved,
        -> null
    }

    private fun CreateRoomStatus.toCoreStatus(): ChatRoomRegistrationStatus = when (this) {
        CreateRoomStatus.New -> ChatRoomRegistrationStatus.NEW
        CreateRoomStatus.Exists -> ChatRoomRegistrationStatus.EXISTS
    }
}
