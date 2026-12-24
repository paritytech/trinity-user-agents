package io.paritytech.polkadotapp.feature_products_impl.domain.worker

import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.TrUAPIChatWorker
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.job
import timber.log.Timber
import uniffi.truapi.ProductId
import javax.inject.Inject

class ProductChatWorkerFactory @Inject constructor(
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
    private val dispatchers: CoroutineDispatchers,
) {
    suspend fun claim(productId: ProductId, messaging: ProductChatMessaging, scope: CoroutineScope): Result<ProductWorker> =
        runtimeProvider.runtime().mapCatching { runtime ->
            val owner = scope.coroutineContext.job
            check(owner.isActive) { "Chat for ${productId.value} stopped before the runtime was ready" }
            val claim = checkNotNull(runtime.claimWorker(productId)) { "The active stack does not serve ${productId.value}" }
            owner.invokeOnCompletion {
                runCatching { claim.release() }
                    .onFailure { Timber.w(it, "TrUAPI worker claim release failed for %s", productId.value) }
            }
            TrUAPIChatWorker(productId, runtime, claim, messaging, scope, dispatchers)
        }
}
