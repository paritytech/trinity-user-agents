package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models

import io.paritytech.polkadotapp.common.utils.InformationSize

data class DeviceTransferReceiverUiState(
    val step: DeviceTransferReceiverStep,
    val oldPhone: DeviceTransferPhoneModel?,
    val offersActivation: Boolean,
    val sheet: DeviceTransferReceiverSheet?,
    val activation: DeviceTransferActivationState,
)

data class DeviceTransferPhoneModel(
    val model: String,
    val operatingSystem: String,
)

sealed interface DeviceTransferReceiverStep {
    data object Start : DeviceTransferReceiverStep

    data object ActivePhoneUnknown : DeviceTransferReceiverStep

    data object Waiting : DeviceTransferReceiverStep

    data object Connecting : DeviceTransferReceiverStep

    data class Transferring(val progress: DeviceTransferProgressModel) : DeviceTransferReceiverStep

    data class Reconnecting(val lastProgress: DeviceTransferProgressModel?) : DeviceTransferReceiverStep

    data object Finishing : DeviceTransferReceiverStep

    data object Done : DeviceTransferReceiverStep

    data object Declined : DeviceTransferReceiverStep

    data object CancelledOnOldPhone : DeviceTransferReceiverStep

    data object Failed : DeviceTransferReceiverStep
}

sealed interface DeviceTransferProgressModel {
    val fraction: Float

    data class Data(override val fraction: Float) : DeviceTransferProgressModel

    data class Files(
        override val fraction: Float,
        val received: InformationSize,
        val total: InformationSize,
    ) : DeviceTransferProgressModel
}

enum class DeviceTransferReceiverSheet {
    CANCEL_TRANSFER,
    ACTIVATE_WITHOUT_TRANSFER,
    ACTIVATE_WITH_UNKNOWN_ACTIVE_PHONE,
}

enum class DeviceTransferActivationState {
    IDLE,
    IN_PROGRESS,
    FAILED,
}
