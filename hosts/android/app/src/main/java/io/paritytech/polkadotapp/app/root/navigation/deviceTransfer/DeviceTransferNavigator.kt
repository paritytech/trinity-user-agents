package io.paritytech.polkadotapp.app.root.navigation.deviceTransfer

import io.paritytech.polkadotapp.app.R
import io.paritytech.polkadotapp.app.root.navigation.BaseNavigator
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import io.paritytech.polkadotapp.common.utils.toPayloadBundle
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferRouter
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferSenderPayload
import javax.inject.Inject

class DeviceTransferNavigator @Inject constructor(
    navigationHolder: NavigationHolder,
) : BaseNavigator(navigationHolder), DeviceTransferRouter {
    override fun openMain() {
        performNavigation(R.id.action_global_to_main_graph)
    }

    override fun openDeviceTransferReceiver() {
        performNavigation(R.id.action_global_to_deviceTransferReceiverFragment)
    }

    override fun openDeviceTransferSender(payload: DeviceTransferSenderPayload) {
        performNavigation(R.id.action_global_to_deviceTransferSenderFragment, args = payload.toPayloadBundle())
    }
}
