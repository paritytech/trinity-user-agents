package io.paritytech.polkadotapp.feature_chats_impl.data.hop.compaction

import android.content.Context
import androidx.hilt.work.HiltWorker
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import dagger.assisted.Assisted
import dagger.assisted.AssistedInject
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.common.utils.toWorkerResult
import io.paritytech.polkadotapp.feature_chats_impl.data.hop.transfer.TransferQueueProcessor
import io.paritytech.polkadotapp.feature_chats_impl.data.hop.transfer.enqueueDelayedTransfer
import io.paritytech.polkadotapp.feature_chats_impl.data.hop.transfer.enqueueQuietTransfer
import io.paritytech.polkadotapp.feature_device_sync_api.data.worker.runWorkOnThisInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationStateProvider

@HiltWorker
class CompactionExpansionWorker @AssistedInject constructor(
    @Assisted appContext: Context,
    @Assisted parameters: WorkerParameters,
    private val transferQueueProcessor: TransferQueueProcessor,
    private val transferQueue: CompactionExpansionTransferQueue,
    private val activeInstallationStateProvider: ActiveInstallationStateProvider,
) : CoroutineWorker(appContext, parameters) {
    override suspend fun doWork(): Result = activeInstallationStateProvider.runWorkOnThisInstallation {
        val processed = runCancellableCatching { transferQueueProcessor.processPending(transferQueue) }

        transferQueue.soonestNextAttemptAt()?.let { soonest ->
            enqueueDelayedTransfer<CompactionExpansionWorker>(applicationContext, WORK_ID, soonest)
        }

        processed.toWorkerResult(retryOnFailure = true)
    }

    companion object {
        private const val WORK_ID = "HopCompactionExpansion"

        fun startExpansionWork(context: Context) = enqueueQuietTransfer<CompactionExpansionWorker>(context, WORK_ID)
    }
}
