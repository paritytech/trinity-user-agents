package io.paritytech.polkadotapp.feature_products_impl.domain.worker

import dagger.Lazy
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.BindableProductsBotApi
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.TrUAPIChatWorker
import kotlinx.coroutines.CoroutineScope
import uniffi.truapi.ProductId
import javax.inject.Inject

/**
 * Builds and starts a product's headless worker. Injected into [ProductWorkerRefCounter] once at
 * startup so the ref counter can be exercised without a real runtime, and so the product dependency
 * graph is assembled before any worker boots.
 */
interface WorkerBootFactory {
    /**
     * Boots the worker for [productId] on [scope], wiring [botApi] as its host-call surface.
     * Throws if the runtime cannot claim the product. The core retries a worker whose module fails to start.
     */
    suspend fun boot(
        productId: ProductId,
        botApi: BindableProductsBotApi,
        scope: CoroutineScope,
    ): ProductWorker
}

class RealWorkerBootFactory @Inject constructor(
    private val runtimeProvider: Lazy<TrUAPIHostRuntimeProvider>,
    private val dispatchers: CoroutineDispatchers,
) : WorkerBootFactory {
    override suspend fun boot(
        productId: ProductId,
        botApi: BindableProductsBotApi,
        scope: CoroutineScope,
    ): ProductWorker = TrUAPIChatWorker(
        productId = productId,
        runtime = runtimeProvider.get().runtime().getOrThrow(),
        chatMessaging = botApi,
        scope = scope,
        dispatchers = dispatchers,
    )
}
