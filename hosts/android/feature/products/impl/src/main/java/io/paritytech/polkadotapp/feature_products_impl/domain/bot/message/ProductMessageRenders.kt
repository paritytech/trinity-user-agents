package io.paritytech.polkadotapp.feature_products_impl.domain.bot.message

import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorker
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.WhileSubscribed
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.transform
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

@Singleton
class ProductMessageRenders @Inject constructor(
    dispatchers: CoroutineDispatchers,
    private val renderObservers: Set<@JvmSuppressWildcards ProductMessageRenderObserver>,
) {
    private data class Key(val productId: ProductId, val messageId: ChatMessageId)

    private class Render(val worker: ProductWorker, val scope: CoroutineScope, val state: StateFlow<LoadingState<JsWidget>>)

    private class NoTreeDrawn : Exception("no tree was drawn within $FIRST_TREE_WINDOW")

    private val scope = CoroutineScope(SupervisorJob() + dispatchers.computation)

    private val renders = object : LinkedHashMap<Key, Render>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Key, Render>): Boolean {
            val overCapacity = size > MAX_RENDERS
            if (overCapacity) eldest.value.scope.cancel()
            return overCapacity
        }
    }

    fun render(
        product: Product,
        worker: ProductWorker,
        roomId: ProductChatIdParameter?,
        messageId: ChatMessageId,
        content: ProductsMessageContent,
    ): StateFlow<LoadingState<JsWidget>> = synchronized(renders) {
        val key = Key(product.id, messageId)
        val kept = renders[key]
        if (kept != null && kept.worker === worker && kept.state.value !is LoadingState.Error) return kept.state

        // stateIn never completes on its own, so a replaced render has to be cancelled.
        kept?.scope?.cancel()
        val renderScope = scope.childScope()
        val state = trees(product, worker, roomId, messageId, content)
            .stateIn(renderScope, SharingStarted.WhileSubscribed(STREAM_KEEP_ALIVE), LoadingState.Loading)
        renders[key] = Render(worker, renderScope, state)
        state
    }

    private fun trees(
        product: Product,
        worker: ProductWorker,
        roomId: ProductChatIdParameter?,
        messageId: ChatMessageId,
        content: ProductsMessageContent,
    ): Flow<LoadingState<JsWidget>> {
        // Outlives one collection: a stream reopened behind a drawn tree must not replace it with a failure.
        var drew = false
        val results = flow { emitAll(worker.renderMessage(roomId, messageId, content.messageType, content.data)) }
            .catch { error -> emit(Result.failure(error)) }
            .logFailure("Error receiving render update for message $messageId in ${product.id}")
        val timeout = flow<Result<JsWidget>> {
            delay(FIRST_TREE_WINDOW)
            emit(Result.failure(NoTreeDrawn()))
        }

        return merge(results, timeout).transform { result ->
            result
                .onSuccess { widget ->
                    drew = true
                    emit(LoadingState.Loaded(widget))
                    renderObservers.forEach { it.onMessageRendered(product.id) }
                }
                .onFailure { error -> if (!drew) emit(LoadingState.Error(error)) }
        }
    }

    companion object {
        // Covers a worker booting from cold.
        val FIRST_TREE_WINDOW = 15.seconds

        // Long enough that leaving a chat and coming back reopens nothing.
        val STREAM_KEEP_ALIVE = 1.minutes

        const val MAX_RENDERS = 100
    }
}
