package io.paritytech.polkadotapp.feature_device_sync_api.presentation

import io.paritytech.polkadotapp.common.presentation.navigation.ReturnableRouter

interface DeviceTransferRouter : ReturnableRouter {
    fun openMain()

    fun openDeviceTransferReceiver()

    fun openDeviceTransferSender(payload: DeviceTransferSenderPayload)
}
