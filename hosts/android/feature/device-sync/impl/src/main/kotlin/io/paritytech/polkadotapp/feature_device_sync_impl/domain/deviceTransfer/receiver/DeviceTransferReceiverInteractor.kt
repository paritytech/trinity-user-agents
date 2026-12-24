package io.paritytech.polkadotapp.feature_device_sync_impl.domain.deviceTransfer.receiver

import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferReceiverCoordinator
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferState
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

class DeviceTransferReceiverInteractor @Inject constructor(
    private val receiverCoordinator: DeviceTransferReceiverCoordinator,
    private val activeInstallationManager: ActiveInstallationManager,
) {
    fun observeTransferState(): Flow<DeviceTransferState> = receiverCoordinator.state

    fun observeInstallationStatus(): Flow<InstallationStatus> = activeInstallationManager.status

    fun startTransfer() {
        receiverCoordinator.start()
    }

    fun cancelTransfer() {
        receiverCoordinator.cancel()
    }

    context(diagnostics: StalenessReportCollector)
    suspend fun activateWithoutTransfer(): Result<Unit> {
        return receiverCoordinator.activateWithoutTransfer()
    }
}
