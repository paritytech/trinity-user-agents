package io.paritytech.polkadotapp.app.root.presentation.debug.featureFlags

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.app.root.presentation.debug.featureFlags.compose.FeatureFlagsScreen
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment

@AndroidEntryPoint
class FeatureFlagsFragment : BaseComposeFragment<FeatureFlagsViewModel>() {
    override val viewModel: FeatureFlagsViewModel by viewModels()

    @Composable
    override fun Screen() {
        FeatureFlagsScreen(viewModel)
    }
}
