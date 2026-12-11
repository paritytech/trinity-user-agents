package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.compose.BackupStatusScreen

@AndroidEntryPoint
class BackupStatusFragment : BaseComposeFragment<BackupStatusViewModel>() {
    override val viewModel: BackupStatusViewModel by viewModels()

    @Composable
    override fun Screen() {
        BackupStatusScreen(viewModel)
    }
}
