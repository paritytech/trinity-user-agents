package io.paritytech.polkadotapp.feature_products_impl.presentation.initialization

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.presentation.AppLifecycleObserver
import io.paritytech.polkadotapp.common.presentation.subscribeIsForeground
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapCancellableCatching
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import io.paritytech.polkadotapp.feature_products_api.model.PrivilegedProducts
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductWorkerArchive
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.ProductServingHostResolver
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import uniffi.truapi.ExecutableKind
import uniffi.truapi.ProductId
import javax.inject.Inject

/**
 * Downloads the archives the privileged products run from before anything opens them, so a chat,
 * a pinned card or Collectibles opens from disk even on a fresh install. Each refresh downloads
 * the latest version on chain; a version published later is used from the next launch.
 */
class PrivilegedProductArchivesRefresher @Inject constructor(
    private val appLifecycleObserver: AppLifecycleObserver,
    private val dotNsTldProvider: DotNsTldProvider,
    private val servingHostResolver: ProductServingHostResolver,
    private val dotNsResolver: DotNsResolver,
    private val workerArchive: ProductWorkerArchive,
) : AppInitializer {
    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> = runCancellableCatching {
        appLifecycleObserver.subscribeIsForeground()
            .filter { it }
            .onEach { refresh() }
            .launchIn(scope)
    }

    context(scope: ComputationalScope)
    private suspend fun refresh() {
        val targets = dotNsTldProvider.getTld()
            .mapCancellableCatching(PrivilegedProducts::refreshTargets)
            .logFailure("Privileged products are unavailable, skipping their refresh")
            .getOrNull() ?: return

        targets.forEach { target ->
            target.kinds.forEach { kind ->
                scope.launch {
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
