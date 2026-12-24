package io.paritytech.polkadotapp.feature_device_sync_impl.domain.deviceTransfer.sender

import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferSenderCoordinator
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferState
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

class DeviceTransferSenderInteractor @Inject constructor(
    private val senderCoordinator: DeviceTransferSenderCoordinator,
) {
    fun observeTransferState(): Flow<DeviceTransferState> = senderCoordinator.state

    fun cancelTransfer() {
        senderCoordinator.cancel()
    }
}
