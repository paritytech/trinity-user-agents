package io.paritytech.polkadotapp.feature_products_impl.presentation.initialization

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.presentation.AppLifecycleObserver
import io.paritytech.polkadotapp.common.presentation.subscribeIsForeground
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import io.paritytech.polkadotapp.feature_products_api.model.PrivilegedProducts
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductWorkerArchive
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.ProductServingHostResolver
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.launch
import uniffi.truapi.ExecutableKind
import uniffi.truapi.ProductId
import uniffi.truapi.Stack
import javax.inject.Inject

/**
 * Downloads the archives the privileged products run from before anything opens them, so a chat,
 * a pinned card or Collectibles opens from disk even on a fresh install. Each refresh downloads
 * the latest version on chain; a version published later is used from the next launch.
 */
class PrivilegedProductArchivesRefresher @Inject constructor(
    private val appLifecycleObserver: AppLifecycleObserver,
    private val stack: Stack?,
    private val servingHostResolver: ProductServingHostResolver,
    private val dotNsResolver: DotNsResolver,
    private val workerArchive: ProductWorkerArchive,
) : AppInitializer {
    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> = runCancellableCatching {
        scope.launch {
            appLifecycleObserver.subscribeIsForeground()
                .filter { it }
                .collectLatest { refresh() }
        }
    }

    // A new return to the foreground cancels a round still downloading, which would fetch versions
    // the chain may no longer name.
    private suspend fun refresh() = coroutineScope {
        PrivilegedProducts.refreshTargets(stack).forEach { target ->
            target.kinds.forEach { kind ->
                launch {
                    download(target.productId, kind)
                        .logFailure("Failed to refresh the $kind archive of privileged product ${target.productId.value}")
                }
            }
        }
    }

    private suspend fun download(productId: ProductId, kind: ExecutableKind): Result<Unit> = when (kind) {
        ExecutableKind.APP, ExecutableKind.WIDGET -> servingHostResolver.servingHostFor(productId.value, kind)
            .flatMap { servingHost -> dotNsResolver.prefetch(servingHost) }

        ExecutableKind.WORKER -> workerArchive.prefetch(productId)
    }
}
