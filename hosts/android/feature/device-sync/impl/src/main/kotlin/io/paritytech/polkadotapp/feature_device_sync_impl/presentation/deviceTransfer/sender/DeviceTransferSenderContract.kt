package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender

import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.models.DeviceTransferSenderUiState
import kotlinx.coroutines.flow.StateFlow

interface DeviceTransferSenderContract {
    val state: StateFlow<DeviceTransferSenderUiState>

    fun onCancelClick()

    fun onCancelTransferConfirmed()

    fun onCancelConfirmationDismissed()

    fun onBackToChatsClick()

    fun onBackClick()
}
