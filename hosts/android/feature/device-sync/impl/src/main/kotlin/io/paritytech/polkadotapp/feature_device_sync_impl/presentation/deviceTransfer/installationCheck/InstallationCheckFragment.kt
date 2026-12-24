package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.installationCheck

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.installationCheck.compose.InstallationCheckScreen

@AndroidEntryPoint
class InstallationCheckFragment : BaseComposeFragment<InstallationCheckViewModel>() {
    override val viewModel: InstallationCheckViewModel by viewModels()

    @Composable
    override fun Screen() {
        InstallationCheckScreen()
    }
}
