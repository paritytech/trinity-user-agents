package io.paritytech.polkadotapp.feature_device_sync_impl.domain.deviceTransfer.request

import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequest
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestListener
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferSenderCoordinator
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.PendingCoinageActivityCounter
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

class DeviceTransferRequestInteractor @Inject constructor(
    private val requestListener: DeviceTransferRequestListener,
    private val senderCoordinator: DeviceTransferSenderCoordinator,
    private val pendingCoinageActivityCounter: PendingCoinageActivityCounter,
) {
    fun observePendingRequest(): Flow<DeviceTransferRequest?> = requestListener.observePendingRequest()

    suspend fun shouldWarnAboutPendingPayments(): Boolean {
        return pendingCoinageActivityCounter.count()
            .logFailure("Device transfer: failed to count pending coinage activity")
            .map { !it.isEmpty }
            .getOrDefault(true)
    }

    fun confirm(request: DeviceTransferRequest) {
        senderCoordinator.confirm(request)
    }

    fun decline(request: DeviceTransferRequest) {
        senderCoordinator.reject(request)
    }
}
