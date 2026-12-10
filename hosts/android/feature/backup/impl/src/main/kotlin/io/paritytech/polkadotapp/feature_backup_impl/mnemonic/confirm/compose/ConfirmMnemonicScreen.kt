package io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.compose

import android.icu.text.MessageFormat
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.mnemonic.model.Word
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.ConfirmMnemonicViewModel
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.compose.components.MnemonicConfirmation
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.models.ConfirmationState
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.WalletSetupScaffold
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.WalletSetupTexts
import kotlinx.collections.immutable.toImmutableList
import io.paritytech.polkadotapp.common.R as RCommon

private const val PREVIEW_WORD_COUNT = 12
private const val PREVIEW_PLACED_COUNT = 5

@Composable
fun ConfirmMnemonicScreen(viewModel: ConfirmMnemonicViewModel) {
    val confirmationState by viewModel.confirmationState.collectAsStateWithLifecycle()
    val inProgress by viewModel.inProgress.collectAsStateWithLifecycle()

    BackHandler { viewModel.onBackClick() }

    ConfirmMnemonicScreenInternal(
        onBackAction = viewModel::onBackClick,
        confirmationState = confirmationState,
        onAdd = viewModel::onAdd,
        onRemove = viewModel::onRemove,
        onContinueAction = viewModel::onContinue,
        inProgress = inProgress
    )
}

@Composable
private fun ConfirmMnemonicScreenInternal(
    onBackAction: () -> Unit,
    confirmationState: ConfirmationState,
    onContinueAction: () -> Unit,
    onAdd: (Word) -> Unit,
    onRemove: (Word) -> Unit,
    inProgress: Boolean
) {
    WalletSetupScaffold(
        title = stringResource(RCommon.string.wallet_setup_phrase_toolbar_title),
        onBackClick = onBackAction,
        verticalArrangement = Arrangement.Top
    ) {
        WalletSetupTexts(
            title = confirmationState.promptTitle(),
            description = stringResource(
                RCommon.string.confirm_phrase_placed_count,
                confirmationState.placedCount,
                confirmationState.totalCount
            )
        )

        VerticalSpacer { extraLarge }

        MnemonicConfirmation(confirmationState = confirmationState, onAdd = onAdd, onRemove = onRemove)

        ConfirmPhraseButton(confirmationState = confirmationState, inProgress = inProgress, onContinue = onContinueAction)
    }
}

// The last placed word submits on its own; the enabled button is there to retry after a failed submission.
@Composable
private fun ConfirmPhraseButton(confirmationState: ConfirmationState, inProgress: Boolean, onContinue: () -> Unit) {
    if (confirmationState.isComplete) {
        PolkadotTextButton(
            text = stringResource(RCommon.string.common_continue),
            loading = inProgress,
            onClick = onContinue
        )
    } else {
        val wordsToGo = confirmationState.totalCount - confirmationState.placedCount

        PolkadotTextButton(
            text = pluralStringResource(RCommon.plurals.confirm_phrase_words_to_go, wordsToGo, wordsToGo),
            enabled = false,
            onClick = {}
        )
    }
}

@Composable
private fun ConfirmationState.promptTitle(): String = when {
    isComplete -> stringResource(RCommon.string.confirm_phrase_all_placed_title)
    placedCount == 0 -> stringResource(RCommon.string.confirm_phrase_first_word_title)
    else -> nextWordTitle(position = placedCount + 1)
}

// The title is an ICU selectordinal pattern, so each locale writes its own ordinal ("6th").
@Composable
private fun nextWordTitle(position: Int): String {
    val titlePattern = stringResource(RCommon.string.confirm_phrase_next_word_title)
    val locale = LocalConfiguration.current.locales[0]

    return remember(titlePattern, locale, position) {
        val titleFormat = MessageFormat(titlePattern, locale)
        val formatArguments = arrayOf<Any>(position)

        titleFormat.format(formatArguments)
    }
}

@Preview
@Composable
private fun ConfirmMnemonicScreenPreview() {
    val words = List(PREVIEW_WORD_COUNT) { Word(it + 1, "word${it + 1}") }

    PolkadotTheme {
        ConfirmMnemonicScreenInternal(
            onBackAction = {},
            confirmationState = ConfirmationState(
                addedWords = words.take(PREVIEW_PLACED_COUNT).toImmutableList(),
                allWords = words.toImmutableList(),
            ),
            onContinueAction = {},
            onAdd = {},
            onRemove = {},
            inProgress = false
        )
    }
}
