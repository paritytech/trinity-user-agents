package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import io.parity.truapi.TrUAPIProductExecution
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomResult
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import io.paritytech.polkadotapp.feature_products_impl.domain.jsEngine.HostCallException
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ModalityApiSlot
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.WeakModalityApiSlot
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import java.lang.ref.WeakReference

private const val MESSAGING_NOT_SUPPORTED_CODE = "messaging_not_supported"

// The chat messaging a shared worker boots with. Its calls route to whatever ProductChatMessaging is
// bound in chatSlot, and fail cleanly when nothing is bound.
class BindableProductsBotApi : ProductChatMessaging {
    private val chatSlot: ModalityApiSlot<ProductChatMessaging> = WeakModalityApiSlot()
    private var execution: WeakReference<TrUAPIProductExecution>? = null

    @Synchronized
    fun attach(worker: TrUAPIProductExecution) {
        execution = WeakReference(worker)
        worker.setChatEnabled(chatSlot.tryUse().isSuccess)
    }

    @Synchronized
    fun bind(messaging: ProductChatMessaging) {
        chatSlot.set(messaging)
        execution?.get()?.setChatEnabled(true)
    }

    @Synchronized
    fun unbind(messaging: ProductChatMessaging) {
        if (chatSlot.tryUse().getOrNull() !== messaging) return
        execution?.get()?.setChatEnabled(false)
        chatSlot.clear(messaging)
    }

    override suspend fun createRoom(request: CreateProductRoomRequest): Result<CreateProductRoomResult> {
        return chatSlot.tryUse().fold(
            onSuccess = { it.createRoom(request) },
            onFailure = { messagingNotSupported() },
        )
    }

    override suspend fun sendMessage(
        chatIdParameter: ProductChatIdParameter,
        message: ProductBotMessage,
    ): Result<ChatMessageId> {
        return chatSlot.tryUse().fold(
            onSuccess = { it.sendMessage(chatIdParameter, message) },
            onFailure = { messagingNotSupported() },
        )
    }

    override suspend fun setRoomFooter(chatIdParameter: ProductChatIdParameter, footer: ProductRoomFooter): Result<Unit> {
        return chatSlot.tryUse().fold(
            onSuccess = { it.setRoomFooter(chatIdParameter, footer) },
            onFailure = { messagingNotSupported() },
        )
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    override fun subscribeChatRooms(): Flow<List<ProductChatRoom>> {
        return chatSlot.bound.flatMapLatest { it?.subscribeChatRooms() ?: flowOf(emptyList()) }
    }

    private fun <T> messagingNotSupported(): Result<T> = Result.failure(
        HostCallException(MESSAGING_NOT_SUPPORTED_CODE, "Product messaging is not supported in this context")
    )
}
