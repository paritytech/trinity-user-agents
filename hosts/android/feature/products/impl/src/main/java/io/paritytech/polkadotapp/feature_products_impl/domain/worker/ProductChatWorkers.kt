package io.paritytech.polkadotapp.feature_products_impl.domain.worker

import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.TrUAPIChatWorker
import kotlinx.coroutines.CoroutineScope
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton

/** What a product's chat extension needs from the product's worker. The core starts and stops the worker itself. */
interface ProductChatWorkers {
    suspend fun claim(productId: ProductId, messaging: ProductChatMessaging, scope: CoroutineScope): Result<ProductWorker>
}

@Singleton
class RealProductChatWorkers @Inject constructor(
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
    private val dispatchers: CoroutineDispatchers,
) : ProductChatWorkers {
    override suspend fun claim(productId: ProductId, messaging: ProductChatMessaging, scope: CoroutineScope): Result<ProductWorker> =
        runtimeProvider.runtime().mapCatching { runtime ->
            TrUAPIChatWorker(productId, runtime, messaging, scope, dispatchers)
        }
}
