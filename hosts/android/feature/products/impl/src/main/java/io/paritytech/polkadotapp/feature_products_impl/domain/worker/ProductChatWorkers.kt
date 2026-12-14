package io.paritytech.polkadotapp.feature_products_impl.domain.worker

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

    suspend fun claim(productId: ProductId, scope: CoroutineScope): Result<ProductWorker>
}

@Singleton
class RealProductChatWorkers @Inject constructor(
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
    private val dispatchers: CoroutineDispatchers,
) : ProductChatWorkers {
    private val botApis = ConcurrentHashMap<ProductId, BindableProductsBotApi>()

    override fun chatMessaging(productId: ProductId): BindableProductsBotApi =
        botApis.computeIfAbsent(productId) { BindableProductsBotApi() }

    override suspend fun claim(productId: ProductId, scope: CoroutineScope): Result<ProductWorker> =
        runtimeProvider.runtime().mapCatching { runtime ->
            TrUAPIChatWorker(productId, runtime, chatMessaging(productId), scope, dispatchers)
        }
}
