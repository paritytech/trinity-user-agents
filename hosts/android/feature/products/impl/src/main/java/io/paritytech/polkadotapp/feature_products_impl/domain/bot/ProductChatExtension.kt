package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import android.content.Context
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.invokeOnCompletion
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionContext
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionInputSlot
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomStatus
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.DefaultRoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ExternalExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.NewMessagesRoomFilter
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMenuRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMessageRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatPreviewDelegate
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.RoomParticipation
import io.paritytech.polkadotapp.feature_products_api.model.productRoomId
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_api.model.toChatId
import io.paritytech.polkadotapp.feature_products_impl.data.storage.ProductRoomFooterStorage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductMessageRenderObserver
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductMessageRenders
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductsMessageContent
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductsMessageRenderer
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomResult
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductImageResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.product.productIconUri
import io.paritytech.polkadotapp.feature_products_impl.domain.usecase.ResolveProductUseCase
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductChatWorkerFactory
import io.paritytech.polkadotapp.feature_products_impl.presentation.bot.footer.ProductRoomFooterCardRenderer
import io.paritytech.polkadotapp.feature_products_impl.presentation.bot.menu.ProductChatMenuRenderer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import timber.log.Timber

/**
 * Products extension that drives a product's shared worker. Supports multiple rooms — JS scripts can
 * create rooms via [ProductChatMessaging.createRoom].
 *
 * The core runs the worker while this extension claims it. The extension binds its
 * [ProductChatMessaging] as the worker's chat surface while attached, and its claim ends on dispose.
 *
 * Each instance is created by [ProductBotFactory] for a specific [Product].
 *
 * A product the host placed ([ProductChatExtensionOrigin.PlacedByHost]) has its rooms pinned above
 * the rest and offers no removal.
 */
class ProductChatExtension(
    appContext: Context,
    val product: Product,
    private val workerFactory: ProductChatWorkerFactory,
    private val chatSurface: BindableProductsBotApi,
    imageResolver: ProductImageResolver,
    resolveProduct: ResolveProductUseCase,
    private val roomFooterStorage: ProductRoomFooterStorage,
    dispatchers: CoroutineDispatchers,
    renderObservers: Set<ProductMessageRenderObserver>,
    val origin: ProductChatExtensionOrigin = ProductChatExtensionOrigin.InstalledByUser,
) : ExternalExtension() {
    override val id = product.id.toChatExtensionId()

    override val activationStateExternallyControlled: Boolean = false

    override val defaultRoomMetadata: DefaultRoomMetadata = DefaultRoomMetadata(product.name, icon = product.id.productIconUri())

    private val runningWorker = DeferredProductWorker()
    private val messageRenders = ProductMessageRenders(product, runningWorker, dispatchers.computation, renderObservers)
    private val messageRenderer = ProductsMessageRenderer(appContext, product, messageRenders, imageResolver, resolveProduct)

    private class Disposed : Exception("the product's chat extension was disposed")

    private var botScope: CoroutineScope? = null

    // Absent means the text input, the default.
    private val roomFooters = MutableStateFlow(roomFooterStorage.read(product.id))
    private val roomFootersLock = Mutex()

    override fun observeInputSlot(chatId: ChatId): Flow<ChatExtensionInputSlot> {
        val room = chatId.productRoomId(id) ?: return flowOf(ChatExtensionInputSlot.TextInput)
        return roomFooters.map { footers ->
            when (val footer = footers[room] ?: ProductRoomFooter.TextInput) {
                ProductRoomFooter.TextInput -> ChatExtensionInputSlot.TextInput
                ProductRoomFooter.Empty -> ChatExtensionInputSlot.Hidden
                is ProductRoomFooter.Card -> ChatExtensionInputSlot.Card(
                    ProductRoomFooterCardRenderer(room, footer, runningWorker, messageRenderer.imageResolver)
                )
            }
        }.distinctUntilChanged()
    }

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

        // The worker can send a welcome message as soon as the claim starts it.
        val messaging = ChatMessagingBinding(chatExtensionContext)
        chatSurface.chatSlot.set(messaging)
        scope.invokeOnCompletion {
            chatSurface.chatSlot.clear(messaging)
            runningWorker.fail(Disposed())
        }

        scope.launch {
            Timber.d("Starting a bot ${product.name}...")

            chatExtensionContext.subscribeNewMessages(NewMessagesRoomFilter.AnyFromExtension(id))
                .filter { it.origin !is ChatMessageOrigin.Extension }
                .onEach { message -> routeMessage(message) }
                .launchIn(scope)

            workerFactory.claim(product.id, chatSurface, scope)
                .logFailure("No worker to drive the chat of ${product.id.value}")
                .fold(runningWorker::attach, runningWorker::fail)
        }
    }

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is ProductChatExtension) return false
        return product == other.product && origin == other.origin
    }

    override fun hashCode(): Int = product.hashCode()

    override suspend fun dispose() {
        botScope?.cancel()
        botScope = null
        messageRenders.close()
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
        override suspend fun createRoom(request: CreateProductRoomRequest): Result<CreateProductRoomResult> {
            val chatId = request.chatIdParameter.toChatId(id)
            val roomRequest = CreateRoomRequest(chatId, request.name, request.icon?.value)
            val response = extensionContext.createRoom(roomRequest)
            // A product registers its room on every start, and a later version may rename it or change its icon.
            if (response.status == CreateRoomStatus.Exists) {
                extensionContext.updateRoomMetadata(chatId, RoomMetadata(request.name, request.icon?.value))
            }
            return Result.success(CreateProductRoomResult(response.status))
        }

        override suspend fun sendMessage(chatIdParameter: ProductChatIdParameter, message: ProductBotMessage): Result<ChatMessageId> {
            val chatId = chatIdParameter.toChatId(id)
            val chatMessage = extensionContext.sendMessage(chatId, message.toChatMessageContent())
            return Result.success(chatMessage.id)
        }

        override suspend fun setRoomFooter(chatIdParameter: ProductChatIdParameter, footer: ProductRoomFooter): Result<Unit> {
            roomFootersLock.withLock {
                val footers = roomFooters.updateAndGet { rooms ->
                    if (footer == ProductRoomFooter.TextInput) rooms - chatIdParameter else rooms + (chatIdParameter to footer)
                }
                roomFooterStorage.write(product.id, footers)
            }
            return Result.success(Unit)
        }

        override fun subscribeChatRooms(): Flow<List<ProductChatRoom>> {
            return extensionContext.subscribeOwnRooms().map { chatIds ->
                chatIds.mapNotNull { chatId ->
                    chatId.productRoomId(id)?.let { ProductChatRoom(roomId = it.value, participatingAs = RoomParticipation.ROOM_HOST) }
                }
            }
        }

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
