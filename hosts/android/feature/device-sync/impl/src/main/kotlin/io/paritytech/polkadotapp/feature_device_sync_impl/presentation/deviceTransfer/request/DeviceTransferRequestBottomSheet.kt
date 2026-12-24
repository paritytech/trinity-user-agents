package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request

import android.os.Bundle
import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeBottomSheet
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request.compose.DeviceTransferRequestScreen

@AndroidEntryPoint
class DeviceTransferRequestBottomSheet : BaseComposeBottomSheet<DeviceTransferRequestViewModel>() {
    override val viewModel: DeviceTransferRequestViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        isCancelable = false
    }

    @Composable
    override fun Screen() {
        DeviceTransferRequestScreen(contract = viewModel)
    }
}
