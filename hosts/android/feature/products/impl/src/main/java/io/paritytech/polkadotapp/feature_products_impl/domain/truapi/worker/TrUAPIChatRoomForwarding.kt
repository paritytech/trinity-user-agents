package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import uniffi.truapi.WorkerExecution
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.toCoreChatRoom
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.retryWhen
import timber.log.Timber
import uniffi.truapi.ProductId

class TrUAPIChatRoomForwarding(
    private val productId: ProductId,
    private val execution: WorkerExecution,
    private val chatMessaging: ProductChatMessaging,
) {
    suspend fun forward() = chatMessaging.subscribeChatRooms()
        .retryWhen { failure, attempt ->
            if (failure is CancellationException) return@retryWhen false
            Timber.w(failure, "TrUAPI chat room forwarding for %s failed; resubscribing", productId.value)
            delay(reopenBackoff(attempt))
            true
        }
        .collect(::notify)

    @Suppress("TooGenericExceptionCaught")
    private fun notify(rooms: List<ProductChatRoom>) {
        try {
            execution.notifyChatRoomsChanged(rooms.map { it.toCoreChatRoom() })
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            Timber.w(error, "TrUAPI chat room forwarding for %s dropped a room list", productId.value)
        }
    }
}
