package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.compose.DeviceTransferReceiverScreen

@AndroidEntryPoint
class DeviceTransferReceiverFragment : BaseComposeFragment<DeviceTransferReceiverViewModel>() {
    override val viewModel: DeviceTransferReceiverViewModel by viewModels()

    @Composable
    override fun Screen() {
        DeviceTransferReceiverScreen(contract = viewModel)
    }
}
