package io.paritytech.polkadotapp.feature_backup_impl.presentation.writeDownPhrase

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.design.utils.SensitiveScreenEffect
import io.paritytech.polkadotapp.feature_backup_impl.presentation.writeDownPhrase.compose.WriteDownPhraseScreen

@AndroidEntryPoint
class WriteDownPhraseFragment : BaseComposeFragment<WriteDownPhraseViewModel>() {
    override val viewModel: WriteDownPhraseViewModel by viewModels()

    @Composable
    override fun Screen() {
        SensitiveScreenEffect(hideFromCapture = true)
        WriteDownPhraseScreen(viewModel)
    }
}
