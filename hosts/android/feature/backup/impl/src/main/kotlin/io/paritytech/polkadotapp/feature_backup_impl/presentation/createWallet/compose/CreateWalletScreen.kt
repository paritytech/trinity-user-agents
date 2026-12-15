package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.tooling.preview.PreviewParameter
import androidx.compose.ui.tooling.preview.PreviewParameterProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletViewModel
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose.components.CreateWalletIntro
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose.components.PasskeyFailedContent
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose.components.WaitingForPasskeyContent
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.CreateWalletUiState
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.toUiState

@Composable
fun CreateWalletScreen(viewModel: CreateWalletViewModel) {
    val state by viewModel.state.collectAsStateWithLifecycle()

    BackHandler { viewModel.onBackClick() }

    CreateWalletScreenInternal(
        state = state,
        onCreatePasskey = viewModel::onCreatePasskey,
        onRetry = viewModel::onRetry,
        onOpenChrome = viewModel::onOpenChrome,
        onUsePhrase = viewModel::onUsePhrase,
        onBackClick = viewModel::onBackClick,
    )
}

@Composable
private fun CreateWalletScreenInternal(
    state: CreateWalletUiState,
    onCreatePasskey: () -> Unit,
    onRetry: (PasskeyRetryAction) -> Unit,
    onOpenChrome: () -> Unit,
    onUsePhrase: () -> Unit,
    onBackClick: () -> Unit,
) {
    when (state) {
        CreateWalletUiState.Intro -> CreateWalletIntro(
            onCreatePasskey = onCreatePasskey,
            onUsePhrase = onUsePhrase,
            onBackClick = onBackClick,
        )
        CreateWalletUiState.WaitingForPasskey -> WaitingForPasskeyContent(onBackClick = onBackClick)
        is CreateWalletUiState.PasskeyFailed -> PasskeyFailedContent(
            state = state,
            onRetry = onRetry,
            onOpenChrome = onOpenChrome,
            onUsePhrase = onUsePhrase,
            onBackClick = onBackClick,
        )
    }
}

private class CreateWalletPreviewStates : PreviewParameterProvider<CreateWalletState> {
    override val values: Sequence<CreateWalletState> = sequenceOf(
        CreateWalletState.Intro,
        CreateWalletState.CreatingPasskey,
        CreateWalletState.PasskeyFailed.Cancelled,
        CreateWalletState.PasskeyFailed.Transient,
        CreateWalletState.PasskeyFailed.NoScreenLock,
        CreateWalletState.PasskeyFailed.PasswordManagerLocked(isUnlockingInChrome = false),
        CreateWalletState.PasskeyFailed.Unavailable,
    )
}

@Preview
@Composable
private fun CreateWalletScreenPreview(
    @PreviewParameter(CreateWalletPreviewStates::class) state: CreateWalletState,
) {
    PolkadotTheme {
        CreateWalletScreenInternal(
            state = state.toUiState(),
            onCreatePasskey = {},
            onRetry = {},
            onOpenChrome = {},
            onUsePhrase = {},
            onBackClick = {},
        )
    }
}
