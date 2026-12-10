package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose.CreateWalletScreen

@AndroidEntryPoint
class CreateWalletFragment : BaseComposeFragment<CreateWalletViewModel>() {
    override val viewModel: CreateWalletViewModel by viewModels()

    @Composable
    override fun Screen() {
        CreateWalletScreen(viewModel)
    }

    override fun onResume() {
        super.onResume()
        viewModel.onScreenResumed()
    }
}
