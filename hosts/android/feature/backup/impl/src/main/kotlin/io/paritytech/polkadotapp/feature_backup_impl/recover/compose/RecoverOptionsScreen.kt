package io.paritytech.polkadotapp.feature_backup_impl.recover.compose

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.tooling.preview.PreviewParameter
import androidx.compose.ui.tooling.preview.PreviewParameterProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaBottomSheetSurface
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.recover.RecoverOptionsState
import io.paritytech.polkadotapp.feature_backup_impl.recover.RecoverOptionsViewModel
import io.paritytech.polkadotapp.feature_backup_impl.recover.RestoreFailure
import io.paritytech.polkadotapp.feature_backup_impl.recover.compose.components.RecoverOptionsList
import io.paritytech.polkadotapp.feature_backup_impl.recover.compose.components.RestoreFailedContent
import io.paritytech.polkadotapp.feature_backup_impl.recover.compose.components.RestoringContent
import io.paritytech.polkadotapp.feature_backup_impl.recover.model.RecoverOptionsUiState
import io.paritytech.polkadotapp.feature_backup_impl.recover.toUiState

@Composable
fun RecoverOptionsScreen(viewModel: RecoverOptionsViewModel) {
    val state by viewModel.state.collectAsStateWithLifecycle()

    BackHandler { viewModel.onBackClick() }

    RecoverOptionsScreenInternal(
        state = state,
        onRestoreFromPasskey = viewModel::onRestoreFromPasskey,
        onRetry = viewModel::onRetry,
        onImportRecoveryPhrase = viewModel::onImportRecoveryPhrase,
        onBackClick = viewModel::onBackClick,
    )
}

@Composable
private fun RecoverOptionsScreenInternal(
    state: RecoverOptionsUiState,
    onRestoreFromPasskey: () -> Unit,
    onRetry: (PasskeyRetryAction) -> Unit,
    onImportRecoveryPhrase: () -> Unit,
    onBackClick: () -> Unit,
) {
    NovaBottomSheetSurface {
        AnimatedContent(targetState = state, label = "RecoverOptionsContent") { shownState ->
            when (shownState) {
                is RecoverOptionsUiState.Options -> RecoverOptionsList(
                    state = shownState,
                    onRestoreFromPasskey = onRestoreFromPasskey,
                    onImportRecoveryPhrase = onImportRecoveryPhrase,
                    onClose = onBackClick,
                )
                RecoverOptionsUiState.Restoring -> RestoringContent()
                is RecoverOptionsUiState.Failed -> RestoreFailedContent(
                    state = shownState,
                    onRetry = onRetry,
                    onImportRecoveryPhrase = onImportRecoveryPhrase,
                )
            }
        }
    }
}

private class RecoverOptionsPreviewStates : PreviewParameterProvider<RecoverOptionsState> {
    override val values: Sequence<RecoverOptionsState> = sequenceOf(
        RecoverOptionsState.Options(isPasskeyRestoreAvailable = true),
        RecoverOptionsState.Options(isPasskeyRestoreAvailable = false),
        RecoverOptionsState.Restoring,
    ) + RestoreFailure.entries.map { RecoverOptionsState.Failed(it) }
}

@Preview
@Composable
private fun RecoverOptionsScreenPreview(
    @PreviewParameter(RecoverOptionsPreviewStates::class) state: RecoverOptionsState,
) {
    PolkadotTheme {
        RecoverOptionsScreenInternal(
            state = state.toUiState(),
            onRestoreFromPasskey = {},
            onRetry = {},
            onImportRecoveryPhrase = {},
            onBackClick = {},
        )
    }
}
