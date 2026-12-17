package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.compose.FeatureFlagsScreen

@AndroidEntryPoint
class FeatureFlagsFragment : BaseComposeFragment<FeatureFlagsViewModel>() {
    override val viewModel: FeatureFlagsViewModel by viewModels()

    @Composable
    override fun Screen() {
        FeatureFlagsScreen(viewModel)
    }
}
