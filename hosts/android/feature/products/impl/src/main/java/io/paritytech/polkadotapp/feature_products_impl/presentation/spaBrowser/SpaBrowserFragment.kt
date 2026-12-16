package io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.fragment.app.viewModels
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.common.presentation.tabbar.BottomNavHeightProvider
import io.paritytech.polkadotapp.design.components.navigationbar.LocalAppNavigationBarInsets
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.compose.SpaBrowserScreen
import javax.inject.Inject

@AndroidEntryPoint
class SpaBrowserFragment : BaseComposeFragment<SpaBrowserViewModel>() {
    override val viewModel: SpaBrowserViewModel by viewModels()

    @Inject
    lateinit var bottomNavHeightProvider: BottomNavHeightProvider

    @Composable
    override fun Screen() {
        val bottomNavHeight by bottomNavHeightProvider.heightDp.collectAsStateWithLifecycle()
        CompositionLocalProvider(
            LocalAppNavigationBarInsets provides WindowInsets(bottom = bottomNavHeight),
        ) {
            SpaBrowserScreen(viewModel)
        }
    }
}
