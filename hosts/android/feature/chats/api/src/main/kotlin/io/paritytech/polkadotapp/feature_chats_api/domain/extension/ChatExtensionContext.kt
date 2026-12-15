package io.paritytech.polkadotapp.feature_chats_api.domain.extension

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductFeedUpdateModel
import kotlinx.coroutines.flow.Flow
import uniffi.truapi.ChatFeedApply
import uniffi.truapi.ChatFeedApplyOutcome
import uniffi.truapi.ChatFeedRead
import uniffi.truapi.ChatFeedSnapshot
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomDeleteDecision
import uniffi.truapi.ChatRoomPreview
import kotlin.reflect.KClass

interface ChatExtensionContext {
    val scope: ComputationalScope

    suspend fun createRoom(request: CreateRoomRequest): CreateRoomResult
    suspend fun deleteRoom(chatId: ChatId)
    suspend fun updateRoomMetadata(chatId: ChatId, metadata: RoomMetadata)

    suspend fun sendMessage(chatId: ChatId, content: ChatMessage.Content): ChatMessage
    suspend fun modifyMessage(chatId: ChatId, messageId: ChatMessageId, content: ChatMessage.Content)
    suspend fun removeMessage(chatId: ChatId, messageId: ChatMessageId)
    suspend fun getPersistedMessages(chatId: ChatId): List<ChatMessage>

    suspend fun setWelcomeMessages(chatId: ChatId, messageBuilder: () -> List<ChatMessage.Content>)

    fun subscribeNewMessages(
        roomFilter: NewMessagesRoomFilter = NewMessagesRoomFilter.Everything,
        contentTypes: Collection<KClass<out ChatMessage.Content>>? = null,
    ): Flow<ChatMessage>

    suspend fun getUnprocessedMessages(
        roomIds: Collection<ChatId>? = null,
        contentTypes: Collection<KClass<out ChatMessage.Content>>? = null,
    ): List<ChatMessage>

    suspend fun markMessageProcessed(chatId: ChatId, messageId: ChatMessageId)

    fun subscribeOwnRooms(): Flow<List<ChatId>>

    // Chat Extension v2. The declaration calls fail with `UnknownChatRoomException` when the extension owns no such room.

    /** What the extension declared for the room. Null when it declared nothing. */
    suspend fun roomDeclarations(chatId: ChatId): ChatRoomDeclarations?

    /**
     * Creates the room, or renames an existing one, and applies the configuration of `create_room` as the core's chat
     * room rules decide it, in one transaction. A change of `product_source` also discards the messages and the
     * preview of the room. A configuration this host cannot keep fails with `UnsupportedChatRoomConfigException` and
     * changes nothing.
     */
    suspend fun createProductRoom(request: CreateRoomRequest, config: ChatRoomConfig): Result<CreateRoomResult>

    /**
     * Stores a message of the extension in one of its rooms, in one transaction with the check that the room exists,
     * and announces it after the commit. Fails with `UnknownChatRoomException` for a room the extension does not have.
     */
    suspend fun postProductRoomMessage(chatId: ChatId, content: ChatMessage.Content): Result<ChatMessage>

    /** Replaces the name and the description of the room. A null [iconChange] keeps the icon of the room. */
    suspend fun setRoomMetadata(chatId: ChatId, name: String, iconChange: RoomIconChange?, metadata: ChatRoomMetadataModel): Result<Unit>

    /** Stores the preview in the layout that the core's chat list rules read. */
    suspend fun setRoomPreview(chatId: ChatId, preview: ChatRoomPreview): Result<Unit>

    /**
     * Removes a room of the extension with its messages and declarations in one transaction, as the core's chat room
     * rules decide. `NothingToDelete` (no such room of this extension) changes nothing. Never fails with
     * `UnknownChatRoomException`.
     */
    suspend fun deleteProductRoom(chatId: ChatId): Result<ChatRoomDeleteDecision>

    /**
     * Reads a room of the extension and the messages that [read] names, for the core to decide one change that the
     * extension pushes to the room. The room is null when it is not a room of this extension.
     */
    suspend fun readFeed(chatId: ChatId, read: ChatFeedRead): Result<ChatFeedSnapshot>

    /**
     * Writes one change that the core decided, if the room still reads as the core read it, in one transaction with
     * that read; otherwise writes nothing and answers the room as it reads now. [update] carries the body that the
     * write stores. An update of a room whose product keeps the messages goes to the room screens that show the room,
     * after the transaction.
     */
    suspend fun applyFeed(chatId: ChatId, apply: ChatFeedApply, update: ProductFeedUpdateModel): Result<ChatFeedApplyOutcome>
}

suspend fun ChatExtensionContext.markMessageProcessed(message: ChatMessage) {
    markMessageProcessed(message.chatId, message.id)
}
