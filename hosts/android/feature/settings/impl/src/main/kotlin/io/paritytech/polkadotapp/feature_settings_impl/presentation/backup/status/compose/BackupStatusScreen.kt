@file:OptIn(ExperimentalMaterial3Api::class)

package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.compose

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.loading.dataOrNull
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaModalBottomSheet
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.topbar.PolkadotTopBar
import io.paritytech.polkadotapp.design.components.topbar.TopBarTitleAlignment
import io.paritytech.polkadotapp.design.components.topbar.rememberTopBarAction
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.BackupStatusViewModel
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.compose.components.BackupStatusContent
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.compose.components.DoneUpdatingBottomSheet
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.compose.components.MnemonicConfirmationContent
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.compose.components.WhyUpdateBottomSheet
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusKind
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.PasskeyCheckUiState
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun BackupStatusScreen(viewModel: BackupStatusViewModel) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    var isRecoveryPhraseConfirmationVisible by remember { mutableStateOf(false) }
    var isWhyUpdateVisible by remember { mutableStateOf(false) }
    var isDoneUpdatingVisible by remember { mutableStateOf(false) }

    BackupStatusScreenInternal(
        state = state,
        onBackAction = viewModel::back,
        onCheckPasskey = viewModel::onCheckPasskey,
        onSecretPhraseAction = { isRecoveryPhraseConfirmationVisible = true },
        onRestoredBalanceWhyClick = { isWhyUpdateVisible = true },
        onRestoredBalanceCloseClick = { isDoneUpdatingVisible = true },
        onRestoredBalanceUpdateClick = viewModel::onRestoredBalanceUpdateClick
    )

    WhyUpdateBottomSheet(
        isVisible = isWhyUpdateVisible,
        onDismissRequest = { isWhyUpdateVisible = false }
    )

    DoneUpdatingBottomSheet(
        isVisible = isDoneUpdatingVisible,
        onDismissRequest = { isDoneUpdatingVisible = false },
        onConfirm = viewModel::onRestoredBalanceCloseConfirm
    )

    MnemonicConfirmationSheet(
        isVisible = isRecoveryPhraseConfirmationVisible,
        onConfirm = {
            isRecoveryPhraseConfirmationVisible = false
            viewModel.onShowMnemonic()
        },
        onDismiss = { isRecoveryPhraseConfirmationVisible = false }
    )
}

@Composable
private fun MnemonicConfirmationSheet(isVisible: Boolean, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    NovaModalBottomSheet(isVisible = isVisible, onDismissRequest = onDismiss) {
        MnemonicConfirmationContent(onConfirm = onConfirm, onCancel = onDismiss)
    }
}

@Composable
private fun BackupStatusScreenInternal(
    state: LoadingState<BackupStatusUiState>,
    onBackAction: () -> Unit,
    onCheckPasskey: () -> Unit,
    onSecretPhraseAction: () -> Unit,
    onRestoredBalanceWhyClick: () -> Unit,
    onRestoredBalanceCloseClick: () -> Unit,
    onRestoredBalanceUpdateClick: () -> Unit,
) {
    PolkadotSurface {
        Column(modifier = Modifier.fillMaxSize().systemBarsPadding()) {
            BackupStatusTopBar(onBackAction = onBackAction)

            state.dataOrNull?.let { loaded ->
                BackupStatusContent(
                    state = loaded,
                    onCheckPasskey = onCheckPasskey,
                    onSecretPhraseAction = onSecretPhraseAction,
                    onRestoredBalanceWhyClick = onRestoredBalanceWhyClick,
                    onRestoredBalanceCloseClick = onRestoredBalanceCloseClick,
                    onRestoredBalanceUpdateClick = onRestoredBalanceUpdateClick
                )
            }
        }
    }
}

@Composable
private fun BackupStatusTopBar(onBackAction: () -> Unit) {
    PolkadotTopBar(
        title = stringResource(RCommon.string.settings_backup_title),
        navigationAction = rememberTopBarAction(onBackAction),
        titleAlignment = TopBarTitleAlignment.Center
    )
}

@Preview
@Composable
private fun BackupStatusScreenPreview() {
    val state = BackupStatusUiState(
        status = BackupStatusKind.PASSKEY_MISSING,
        passkeyCheck = PasskeyCheckUiState.Available(lastCheckedText = null),
        restoredBalance = null
    )

    PolkadotTheme {
        BackupStatusScreenInternal(
            state = LoadingState.Loaded(state),
            onBackAction = {},
            onCheckPasskey = {},
            onSecretPhraseAction = {},
            onRestoredBalanceWhyClick = {},
            onRestoredBalanceCloseClick = {},
            onRestoredBalanceUpdateClick = {}
        )
    }
}
