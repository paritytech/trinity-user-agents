package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request.models

import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferPhoneModel

data class DeviceTransferRequestUiState(
    val newPhone: DeviceTransferPhoneModel,
    val isPendingPaymentsWarningVisible: Boolean,
)
