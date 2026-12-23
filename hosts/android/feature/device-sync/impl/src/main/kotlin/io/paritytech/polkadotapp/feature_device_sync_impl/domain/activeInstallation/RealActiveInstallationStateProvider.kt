package io.paritytech.polkadotapp.feature_device_sync_impl.domain.activeInstallation

import dagger.Lazy
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationState
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationStateProvider
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.isNotThisInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferSenderCoordinator
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferState
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import javax.inject.Inject

class RealActiveInstallationStateProvider @Inject constructor(
    private val activeInstallationManager: ActiveInstallationManager,
    private val senderCoordinator: Lazy<DeviceTransferSenderCoordinator>,
) : ActiveInstallationStateProvider {
    override fun observeState(): Flow<ActiveInstallationState> {
        return combine(activeInstallationManager.status, senderCoordinator.get().state, ::activeInstallationState).distinctUntilChanged()
    }

    private fun activeInstallationState(status: InstallationStatus, senderState: DeviceTransferState): ActiveInstallationState = when {
        status == InstallationStatus.Unknown -> ActiveInstallationState.UNKNOWN
        status.isNotThisInstallation -> ActiveInstallationState.NOT_THIS_INSTALLATION
        senderState.isHandingOver() -> ActiveInstallationState.HANDING_OVER_TO_ANOTHER_INSTALLATION
        else -> ActiveInstallationState.THIS_INSTALLATION
    }

    private fun DeviceTransferState.isHandingOver(): Boolean = when (this) {
        DeviceTransferState.Idle, is DeviceTransferState.Failed -> false
        DeviceTransferState.WaitingForSender,
        DeviceTransferState.Connecting,
        DeviceTransferState.Reconnecting,
        DeviceTransferState.Transferring,
        is DeviceTransferState.Syncing,
        is DeviceTransferState.Files,
        DeviceTransferState.Finalizing,
        DeviceTransferState.Completed -> true
    }
}
