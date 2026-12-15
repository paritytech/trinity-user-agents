package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import android.content.Context
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionContext
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionInputSlot
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.DefaultRoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ExternalExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.NewMessagesRoomFilter
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomIconChange
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMenuRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMessageRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatPreviewDelegate
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageIds
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnknownChatRoomException
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.RoomParticipation
import io.paritytech.polkadotapp.feature_products_api.model.productRoomId
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_api.model.toChatId
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductRoomFooterRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductsMessageContent
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductsMessageRenderer
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomResult
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductImageResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.product.productIconUri
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.toModel
import io.paritytech.polkadotapp.feature_products_impl.domain.usecase.ResolveProductUseCase
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorkerRefCounter
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.WorkerModalityApi
import io.paritytech.polkadotapp.feature_products_impl.presentation.bot.footer.ProductRoomFooterCardRenderer
import io.paritytech.polkadotapp.feature_products_impl.presentation.bot.menu.ProductChatMenuRenderer
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import timber.log.Timber
import uniffi.truapi.ChatFeedOutcome
import uniffi.truapi.ChatFeedUpdate
import uniffi.truapi.ChatPreviewMessage
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.prepareChatFeedUpdate

/**
 * Products extension that drives a product's shared worker. Supports multiple rooms — JS scripts can
 * create rooms via [ProductChatMessaging.createRoom].
 *
 * The worker itself is owned by [ProductWorkerRefCounter]; this extension is the only consumer that
 * drives it. It binds its [ProductChatMessaging] onto the shared worker while attached and releases
 * the driving lease on dispose.
 *
 * Each instance is created by [ProductBotFactory] for a specific [Product].
 *
 * A product the host placed ([ProductChatExtensionOrigin.PlacedByHost]) has its rooms pinned above
 * the rest and offers no removal.
 */
class ProductChatExtension(
    appContext: Context,
    val product: Product,
    private val workerRefCounter: ProductWorkerRefCounter,
    imageResolver: ProductImageResolver,
    resolveProduct: ResolveProductUseCase,
    private val roomFooters: ProductRoomFooterRepository,
    val origin: ProductChatExtensionOrigin = ProductChatExtensionOrigin.InstalledByUser,
) : ExternalExtension() {
    override val id = product.id.toChatExtensionId()

    override val activationStateExternallyControlled: Boolean = false

    override val defaultRoomMetadata: DefaultRoomMetadata = DefaultRoomMetadata(product.name, icon = product.id.productIconUri())

    private val runningWorker = DeferredProductWorker()
    private val messageRenderer = ProductsMessageRenderer(appContext, product, runningWorker, imageResolver, resolveProduct)

    private class Disposed : Exception("the product's chat extension was disposed")

    private var botScope: CoroutineScope? = null

    // Strong ref to the messaging target bound weakly onto the shared worker; held for our lifetime.
    private var chatMessaging: ProductChatMessaging? = null

    override fun observeInputSlot(chatId: ChatId): Flow<ChatExtensionInputSlot> {
        val room = chatId.productRoomId(id) ?: return flowOf(ChatExtensionInputSlot.TextInput)
        return roomFooters.observeFooter(product.id, room).map { footer ->
            when (footer) {
                ProductRoomFooter.TextInput -> ChatExtensionInputSlot.TextInput
                ProductRoomFooter.Empty -> ChatExtensionInputSlot.Hidden
                is ProductRoomFooter.Card -> ChatExtensionInputSlot.Card(
                    ProductRoomFooterCardRenderer(room, footer, runningWorker, messageRenderer.imageResolver)
                )
            }
        }.distinctUntilChanged()
    }

    override fun productRoomMessage(message: ChatPreviewMessage): ProductRoomMessage = message.toModel(product.id)

    override fun customMessageRenderers(): List<CustomChatMessageRenderer<*>> {
        return listOf(messageRenderer)
    }

    private val chatPreviewDelegate = ProductChatPreviewDelegate(origin)

    override fun customMenuRenderer(chatId: ChatId): CustomChatMenuRenderer =
        ProductChatMenuRenderer(product, chatId, removable = origin == ProductChatExtensionOrigin.InstalledByUser)

    override fun customChatPreviewDelegate(chatId: ChatId): CustomChatPreviewDelegate<*> = chatPreviewDelegate

    context(chatExtensionContext: ChatExtensionContext)
    override fun startGlobalWork() {
        val scope = chatExtensionContext.scope.childScope(supervised = true)
        botScope = scope

        val messaging = ChatMessagingBinding(chatExtensionContext)
        chatMessaging = messaging

        scope.launch {
            Timber.d("Starting a bot ${product.name}...")

            chatExtensionContext.subscribeNewMessages(NewMessagesRoomFilter.AnyFromExtension(id))
                .filter { it.origin !is ChatMessageOrigin.Extension }
                .onEach { message -> routeMessage(message) }
                .launchIn(scope)

            // Enable chat messaging before the worker's started hook so an initial/welcome message
            // routes. The reference is released from the finally so a dispose that races boot never
            // leaks the acquisition.
            val reference = workerRefCounter.acquire(product.id, "chat:${product.id.value}")
            try {
                reference.enableModalityApi(WorkerModalityApi.Chat(messaging))
                // A boot failure must surface as failed calls, not as a chat that waits forever.
                runCatching { reference.worker() }.fold(
                    onSuccess = runningWorker::attach,
                    onFailure = { error ->
                        if (error is CancellationException) throw error
                        Timber.e(error, "No worker to drive the chat of ${product.id.value}")
                        runningWorker.fail(error)
                    },
                )
                awaitCancellation()
            } finally {
                withContext(NonCancellable) { reference.release() }
                // A cell still held by a surviving view model must fail, not wait.
                runningWorker.fail(Disposed())
            }
        }
    }

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is ProductChatExtension) return false
        return product == other.product && origin == other.origin
    }

    override fun hashCode(): Int = product.hashCode()

    override suspend fun dispose() {
        // Cancelling the scope runs the finally in startGlobalWork, which releases the worker lease.
        botScope?.cancel()
        botScope = null
        chatMessaging = null
        Timber.d("Disposed product bot: ${product.name}")
    }

    private suspend fun routeMessage(message: ChatMessage) {
        when (val content = message.content) {
            is ChatMessage.Content.Text -> runningWorker.onUserMessage(message.chatId.productRoomId(id), content.text)
            else -> {}
        }
    }

    private inner class ChatMessagingBinding(
        private val extensionContext: ChatExtensionContext,
    ) : ProductChatMessaging {
        // A new room starts with the text input, so the footer an interrupted delete left under this id goes before
        // the room shows. A room that cannot lose it is not created.
        override suspend fun createRoom(request: CreateProductRoomRequest, config: ChatRoomConfig): Result<CreateProductRoomResult> {
            val chatId = request.chatIdParameter.toChatId(id)
            val roomRequest = CreateRoomRequest(chatId, request.name, request.icon?.value)
            return roomFooters.withRoom(product.id, request.chatIdParameter) {
                runCancellableCatching { roomFooters.clearIfRoomGone(product.id, request.chatIdParameter) { ownsRoom(chatId) } }
                    .flatMap { extensionContext.createProductRoom(roomRequest, config) }
            }.map { CreateProductRoomResult(it.status) }
        }

        override suspend fun sendMessage(chatIdParameter: ProductChatIdParameter, message: ProductBotMessage): Result<ChatMessageId> =
            extensionContext.postProductRoomMessage(chatIdParameter.toChatId(id), message.toChatMessageContent()).map { it.id }

        // The core checked the room before this call; a delete may have run since.
        override suspend fun setRoomFooter(chatIdParameter: ProductChatIdParameter, footer: ProductRoomFooter): Result<Unit> =
            roomFooters.withRoom(product.id, chatIdParameter) {
                runCancellableCatching { ownsRoom(chatIdParameter.toChatId(id)) }.flatMap { owned ->
                    if (owned) {
                        runCancellableCatching { roomFooters.setFooter(product.id, chatIdParameter, footer) }
                    } else {
                        Result.failure(UnknownChatRoomException())
                    }
                }
            }

        override suspend fun applyFeedUpdate(
            chatIdParameter: ProductChatIdParameter,
            update: ChatFeedUpdate,
            persist: Boolean,
        ): Result<ChatFeedOutcome> {
            val chatId = chatIdParameter.toChatId(id)
            val prepared = prepareChatFeedUpdate(ProductMessageIds.chatKey(chatId), update)
            return extensionContext.applyFeedUpdate(chatId, prepared, persist, update.toModel(product.id))
        }

        override fun subscribeChatRooms(): Flow<List<ProductChatRoom>> {
            return extensionContext.subscribeOwnRooms().map { chatIds ->
                chatIds.mapNotNull { chatId ->
                    chatId.productRoomId(id)?.let { ProductChatRoom(roomId = it.value, participatingAs = RoomParticipation.ROOM_HOST) }
                }
            }
        }

        override suspend fun roomDeclarations(chatIdParameter: ProductChatIdParameter): Result<ChatRoomDeclarations?> =
            runCancellableCatching { extensionContext.roomDeclarations(chatIdParameter.toChatId(id)) }

        override suspend fun setRoomMetadata(
            chatIdParameter: ProductChatIdParameter,
            name: String,
            iconChange: RoomIconChange?,
            metadata: ChatRoomMetadataModel,
        ): Result<Unit> = extensionContext.setRoomMetadata(chatIdParameter.toChatId(id), name, iconChange, metadata)

        override suspend fun setRoomPreview(chatIdParameter: ProductChatIdParameter, preview: ChatRoomPreview): Result<Unit> =
            extensionContext.setRoomPreview(chatIdParameter.toChatId(id), preview)

        // The footer is not in the database, so it goes after the room is gone. It goes for a room that was gone
        // already too: a delete that stopped after the database commit left it, and its retry finishes the cleanup.
        // A cleanup that fails fails the delete, so the product can retry it.
        override suspend fun deleteRoom(chatIdParameter: ProductChatIdParameter): Result<Unit> {
            val chatId = chatIdParameter.toChatId(id)
            return roomFooters.withRoom(product.id, chatIdParameter) {
                extensionContext.deleteProductRoom(chatId).flatMap {
                    runCancellableCatching { roomFooters.clearIfRoomGone(product.id, chatIdParameter) { ownsRoom(chatId) } }
                }
            }
        }

        private suspend fun ownsRoom(chatId: ChatId): Boolean = chatId in extensionContext.subscribeOwnRooms().first()

        private fun ProductBotMessage.toChatMessageContent(): ChatMessage.Content = when (this) {
            is ProductBotMessage.Text -> ChatMessage.Content.Text(text)
            is ProductBotMessage.Custom -> {
                val messageContent = ProductsMessageContent(messageType, data, alt)
                ChatMessage.Content.Custom(
                    rendererId = messageRenderer.id,
                    content = Result.success(messageContent)
                )
            }
        }
    }
}
