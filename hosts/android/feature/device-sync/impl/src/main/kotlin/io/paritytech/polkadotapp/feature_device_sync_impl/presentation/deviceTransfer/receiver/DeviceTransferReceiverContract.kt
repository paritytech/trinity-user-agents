package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver

import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportDisplay
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferReceiverUiState
import kotlinx.coroutines.flow.StateFlow

interface DeviceTransferReceiverContract {
    val state: StateFlow<DeviceTransferReceiverUiState>

    val stalenessReport: StalenessReportDisplay

    fun onTransferClick()

    fun onCancelClick()

    fun onCancelTransferConfirmed()

    fun onNoAccessClick()

    fun onMakeThisPhoneActiveClick()

    fun onActivationConfirmed()

    fun onSheetDismissed()

    fun onActivationErrorDismissed()

    fun onContinueClick()

    fun onBackClick()
}
