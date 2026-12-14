package io.paritytech.polkadotapp.feature_products_impl.data.worker

import android.content.Context
import androidx.hilt.work.HiltWorker
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import dagger.assisted.Assisted
import dagger.assisted.AssistedInject
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ChainConnectionRefCounter
import io.paritytech.polkadotapp.chains.multiNetwork.connection.withConnectionEnabled
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.toWorkerResult
import io.paritytech.polkadotapp.feature_products_impl.domain.product.update.ProductUpdater
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService

@HiltWorker
class ProductUpdateWorker @AssistedInject constructor(
    @Assisted appContext: Context,
    @Assisted params: WorkerParameters,
    private val productUpdater: ProductUpdater,
    private val chainRegistry: ChainRegistry,
    private val chainConnectionRefCounter: ChainConnectionRefCounter,
    private val remoteConfigService: RemoteConfigService,
) : CoroutineWorker(appContext, params) {
    override suspend fun doWork(): Result {
        return remoteConfigService.sync()
            .flatMap {
                chainConnectionRefCounter.withConnectionEnabled(chainRegistry.knownChains.assetHub, WORK_NAME) {
                    productUpdater.checkAll()
                }
            }
            .logFailure("Product update check failed")
            .toWorkerResult(retryOnFailure = runAttemptCount < MAX_RETRY_COUNT)
    }

    companion object {
        const val WORK_NAME = "ProductUpdates"
        private const val MAX_RETRY_COUNT = 3
    }
}
