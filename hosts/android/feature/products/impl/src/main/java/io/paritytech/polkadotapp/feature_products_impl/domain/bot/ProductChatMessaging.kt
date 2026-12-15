package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomIconChange
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomResult
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import kotlinx.coroutines.flow.Flow
import uniffi.truapi.ChatFeedApply
import uniffi.truapi.ChatFeedApplyOutcome
import uniffi.truapi.ChatFeedRead
import uniffi.truapi.ChatFeedRoomSnapshot
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomPreview

/**
 * The chat calls of a product worker, which only make sense while a chat surface drives the
 * worker. Chat binds an implementation onto the shared worker when it attaches and unbinds on
 * detach; a headless worker (kept alive only by the funding screen or an operation) has none bound.
 */
interface ProductChatMessaging {
    /**
     * Creates the room, or renames an existing one, and applies [config] as the core's chat room rules decide it, in
     * one transaction. A configuration that the rules refuse fails with `UnsupportedChatRoomConfigException`.
     */
    suspend fun createRoom(request: CreateProductRoomRequest, config: ChatRoomConfig): Result<CreateProductRoomResult>

    suspend fun sendMessage(chatIdParameter: ProductChatIdParameter, message: ProductBotMessage): Result<ChatMessageId>

    /** Sets what [chatIdParameter] shows below its messages, the core's room footer. */
    suspend fun setRoomFooter(chatIdParameter: ProductChatIdParameter, footer: ProductRoomFooter): Result<Unit>

    fun subscribeChatRooms(): Flow<List<ProductChatRoom>>

    // Chat Extension v2. A room that the product does not host fails with `UnknownChatRoomException`.

    /** What the product declared for the room. Null when it declared nothing. */
    suspend fun roomDeclarations(chatIdParameter: ProductChatIdParameter): Result<ChatRoomDeclarations?>


    /** A null [iconChange] keeps the icon of the room. */
    suspend fun setRoomMetadata(
        chatIdParameter: ProductChatIdParameter,
        name: String,
        iconChange: RoomIconChange?,
        metadata: ChatRoomMetadataModel,
    ): Result<Unit>

    suspend fun setRoomPreview(chatIdParameter: ProductChatIdParameter, preview: ChatRoomPreview): Result<Unit>

    /** Removes the room with everything the host keeps for it. A room that is gone already is not an error. */
    suspend fun deleteRoom(chatIdParameter: ProductChatIdParameter): Result<Unit>

    /** Reads the room and the messages [read] names, for the core to decide one feed update. */
    suspend fun readFeed(chatIdParameter: ProductChatIdParameter, read: ChatFeedRead): Result<ChatFeedRoomSnapshot?>

    /** Writes one feed update that the core decided, if the room still reads as the core read it. */
    suspend fun applyFeed(chatIdParameter: ProductChatIdParameter, apply: ChatFeedApply): Result<ChatFeedApplyOutcome>
}

/** What a product room shows below its messages. */
sealed interface ProductRoomFooter {
    data object TextInput : ProductRoomFooter

    data object Empty : ProductRoomFooter

    /** A body the product draws itself, docked under the messages and never shown as a message. */
    data class Card(val messageType: String, val payload: DataByteArray) : ProductRoomFooter
}
