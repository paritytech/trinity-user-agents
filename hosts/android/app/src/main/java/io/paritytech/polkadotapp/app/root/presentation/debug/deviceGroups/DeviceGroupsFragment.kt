package io.paritytech.polkadotapp.app.root.presentation.debug.deviceGroups

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.app.root.presentation.debug.deviceGroups.compose.DeviceGroupsScreen
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment

@AndroidEntryPoint
class DeviceGroupsFragment : BaseComposeFragment<DeviceGroupsViewModel>() {
    override val viewModel: DeviceGroupsViewModel by viewModels()

    @Composable
    override fun Screen() {
        DeviceGroupsScreen(viewModel)
    }
}
