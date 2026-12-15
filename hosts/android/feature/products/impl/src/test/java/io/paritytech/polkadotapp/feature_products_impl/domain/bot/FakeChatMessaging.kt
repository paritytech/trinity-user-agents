package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomIconChange
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomResult
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emptyFlow
import uniffi.truapi.ChatFeedApply
import uniffi.truapi.ChatFeedApplyOutcome
import uniffi.truapi.ChatFeedRead
import uniffi.truapi.ChatFeedRoomSnapshot
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomPreview

class FakeChatMessaging(
    private val rooms: Flow<List<ProductChatRoom>> = emptyFlow(),
    private val onCreateRoom: suspend (CreateProductRoomRequest) -> Result<CreateProductRoomResult> = { notStubbed() },
    private val onSendMessage: suspend (ProductChatIdParameter, ProductBotMessage) -> Result<ChatMessageId> =
        { _, _ -> notStubbed() },
) : ProductChatMessaging {
    val sentText = mutableListOf<Pair<String, String>>()
    val footers = mutableListOf<Pair<ProductChatIdParameter, ProductRoomFooter>>()

    /** The configuration that each `createRoom` keeps, in order. */
    val configs = mutableListOf<Pair<ProductChatIdParameter, ChatRoomConfig>>()

    override suspend fun createRoom(request: CreateProductRoomRequest, config: ChatRoomConfig): Result<CreateProductRoomResult> {
        configs += request.chatIdParameter to config
        return onCreateRoom(request)
    }

    override suspend fun sendMessage(
        chatIdParameter: ProductChatIdParameter,
        message: ProductBotMessage,
    ): Result<ChatMessageId> {
        if (message is ProductBotMessage.Text) sentText += chatIdParameter.value to message.text
        return onSendMessage(chatIdParameter, message)
    }

    override suspend fun setRoomFooter(chatIdParameter: ProductChatIdParameter, footer: ProductRoomFooter): Result<Unit> {
        footers += chatIdParameter to footer
        return Result.success(Unit)
    }

    override fun subscribeChatRooms(): Flow<List<ProductChatRoom>> = rooms

    override suspend fun roomDeclarations(chatIdParameter: ProductChatIdParameter): Result<ChatRoomDeclarations?> =
        Result.success(null)

    override suspend fun setRoomMetadata(
        chatIdParameter: ProductChatIdParameter,
        name: String,
        iconChange: RoomIconChange?,
        metadata: ChatRoomMetadataModel,
    ) = notStubbed<Result<Unit>>()

    override suspend fun setRoomPreview(chatIdParameter: ProductChatIdParameter, preview: ChatRoomPreview) =
        notStubbed<Result<Unit>>()

    override suspend fun deleteRoom(chatIdParameter: ProductChatIdParameter) = notStubbed<Result<Unit>>()

    override suspend fun readFeed(chatIdParameter: ProductChatIdParameter, read: ChatFeedRead) =
        notStubbed<Result<ChatFeedRoomSnapshot?>>()

    override suspend fun applyFeed(chatIdParameter: ProductChatIdParameter, apply: ChatFeedApply) =
        notStubbed<Result<ChatFeedApplyOutcome>>()
}

private fun <T> notStubbed(): T = error("not stubbed by this test")
