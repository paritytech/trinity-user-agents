package io.paritytech.polkadotapp.feature_backup_impl.presentation.writeDownPhrase.compose

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.mnemonic.MnemonicHolder
import io.paritytech.polkadotapp.design.components.mnemonic.model.Word
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.WalletSetupScaffold
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.WalletSetupTexts
import io.paritytech.polkadotapp.feature_backup_impl.presentation.writeDownPhrase.WriteDownPhraseViewModel
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList
import io.paritytech.polkadotapp.common.R as RCommon

private const val PREVIEW_WORD_COUNT = 12

@Composable
fun WriteDownPhraseScreen(viewModel: WriteDownPhraseViewModel) {
    BackHandler { viewModel.onBackClick() }

    WriteDownPhraseScreenInternal(
        words = viewModel.words,
        onWrittenDown = viewModel::onWrittenDown,
        onBackClick = viewModel::onBackClick,
    )
}

@Composable
private fun WriteDownPhraseScreenInternal(
    words: ImmutableList<Word>,
    onWrittenDown: () -> Unit,
    onBackClick: () -> Unit,
) {
    WalletSetupScaffold(
        title = stringResource(RCommon.string.wallet_setup_phrase_toolbar_title),
        onBackClick = onBackClick,
        verticalArrangement = Arrangement.Top
    ) {
        WalletSetupTexts(
            title = stringResource(RCommon.string.write_down_phrase_title),
            description = stringResource(RCommon.string.write_down_phrase_description)
        )

        VerticalSpacer { extraLarge }

        MnemonicHolder(
            modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.extraSmall),
            mnemonic = words
        )

        VerticalSpacer { extraLarge }

        PolkadotTextButton(
            text = stringResource(RCommon.string.write_down_phrase_done_action),
            onClick = onWrittenDown
        )
    }
}

@Preview
@Composable
private fun WriteDownPhraseScreenPreview() {
    val words = List(PREVIEW_WORD_COUNT) { Word(it + 1, "word${it + 1}") }.toImmutableList()

    PolkadotTheme {
        WriteDownPhraseScreenInternal(words = words, onWrittenDown = {}, onBackClick = {})
    }
}
