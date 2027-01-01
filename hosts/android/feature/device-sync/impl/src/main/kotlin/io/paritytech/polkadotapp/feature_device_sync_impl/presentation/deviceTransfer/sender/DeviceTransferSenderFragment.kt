package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.compose.DeviceTransferSenderScreen

@AndroidEntryPoint
class DeviceTransferSenderFragment : BaseComposeFragment<DeviceTransferSenderViewModel>() {
    override val viewModel: DeviceTransferSenderViewModel by viewModels()

    @Composable
    override fun Screen() {
        DeviceTransferSenderScreen(contract = viewModel)
    }
}
