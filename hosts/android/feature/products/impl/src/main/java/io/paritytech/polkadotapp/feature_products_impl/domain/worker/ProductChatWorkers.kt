package io.paritytech.polkadotapp.feature_products_impl.domain.worker

import dagger.Lazy
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.BindableProductsBotApi
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.TrUAPIChatWorker
import kotlinx.coroutines.CoroutineScope
import uniffi.truapi.ProductId
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import javax.inject.Singleton

/** What a product's chat extension needs from the product's worker. The core starts and stops the worker itself. */
interface ProductChatWorkers {
    /** The chat surface the product's worker calls. It routes to whatever the chat extension binds in its slot. */
    fun chatMessaging(productId: ProductId): BindableProductsBotApi

    /**
     * Claims the worker of [productId] for the life of [scope] and returns the handle that drives its chat.
     * Throws if the runtime cannot claim the product. The core retries a worker whose module fails to start.
     */
    suspend fun boot(productId: ProductId, scope: CoroutineScope): ProductWorker
}

@Singleton
class RealProductChatWorkers @Inject constructor(
    // Lazy breaks the Dagger cycle: the runtime builds the worker host, which reads the chat surface here.
    private val runtimeProvider: Lazy<TrUAPIHostRuntimeProvider>,
    private val dispatchers: CoroutineDispatchers,
) : ProductChatWorkers {
    private val botApis = ConcurrentHashMap<ProductId, BindableProductsBotApi>()

    override fun chatMessaging(productId: ProductId): BindableProductsBotApi =
        botApis.computeIfAbsent(productId) { BindableProductsBotApi() }

    override suspend fun boot(productId: ProductId, scope: CoroutineScope): ProductWorker = TrUAPIChatWorker(
        productId = productId,
        runtime = runtimeProvider.get().runtime().getOrThrow(),
        chatMessaging = chatMessaging(productId),
        scope = scope,
        dispatchers = dispatchers,
    )
}
