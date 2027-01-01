package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.models

import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferPhoneModel

data class DeviceTransferSenderUiState(
    val step: DeviceTransferSenderStep,
    val newPhone: DeviceTransferPhoneModel,
    val isCancelConfirmationVisible: Boolean,
)

sealed interface DeviceTransferSenderStep {
    data object Connecting : DeviceTransferSenderStep

    data class SendingData(val fraction: Float) : DeviceTransferSenderStep

    data object SendingFiles : DeviceTransferSenderStep

    data class Reconnecting(val lastDataFraction: Float?) : DeviceTransferSenderStep

    data object Finishing : DeviceTransferSenderStep

    data object CancelledOnNewPhone : DeviceTransferSenderStep
}
