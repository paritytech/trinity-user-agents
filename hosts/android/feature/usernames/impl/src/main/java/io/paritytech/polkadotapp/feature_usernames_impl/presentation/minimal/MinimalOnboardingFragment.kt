package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal

import android.os.Bundle
import android.view.View
import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.feature_backup_api.presentation.CreateWalletPayload
import io.paritytech.polkadotapp.feature_backup_api.presentation.RecoverOptionsPayload
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.compose.MinimalOnboardingScreen

@AndroidEntryPoint
class MinimalOnboardingFragment : BaseComposeFragment<MinimalOnboardingViewModel>() {
    override val viewModel: MinimalOnboardingViewModel by viewModels()

    @Composable
    override fun Screen() {
        MinimalOnboardingScreen(viewModel)
    }

    override fun onViewCreated(view: View, savedInstanceState: Bundle?) {
        super.onViewCreated(view, savedInstanceState)

        observeResult<CreateWalletPayload.Result>(CreateWalletPayload.REQUEST_KEY) { result ->
            when (result) {
                CreateWalletPayload.Result.CREATED -> viewModel.onWalletCreated()
            }
        }

        observeResult<RecoverOptionsPayload.Result>(RecoverOptionsPayload.REQUEST_KEY) { result ->
            when (result) {
                RecoverOptionsPayload.Result.RESTORED -> viewModel.onWalletRestored()
            }
        }
    }
}
