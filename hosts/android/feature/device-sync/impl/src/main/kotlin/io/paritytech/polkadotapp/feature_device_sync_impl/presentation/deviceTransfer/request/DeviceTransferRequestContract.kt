package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request

import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request.models.DeviceTransferRequestUiState
import kotlinx.coroutines.flow.StateFlow

interface DeviceTransferRequestContract {
    val state: StateFlow<DeviceTransferRequestUiState>

    fun onTransferClick()

    fun onTransferAnywayClick()

    fun onDeclineClick()

    fun onPendingPaymentsWarningDismissed()
}
