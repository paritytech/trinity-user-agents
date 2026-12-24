package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.finalization

import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestId
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.DeviceTransferCheckpointStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.DeviceTransferProcessedRequestStorage
import javax.inject.Inject

class DeviceTransferFinalizer @Inject constructor(
    private val activeInstallationManager: ActiveInstallationManager,
    private val processedRequestStorage: DeviceTransferProcessedRequestStorage,
    private val checkpointStorage: DeviceTransferCheckpointStorage,
) {
    suspend fun finalize(ownRequestId: DeviceTransferRequestId): Result<Unit> {
        processedRequestStorage.markProcessed(ownRequestId)

        return with(StalenessReportCollector.NoOp) { activeInstallationManager.activateThisInstallation() }
            .onSuccess { checkpointStorage.clear() }
    }
}
