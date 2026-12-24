package io.paritytech.polkadotapp.feature_backup_impl.recover.compose.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.WalletSetupPrimaryButton
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.WalletSetupSecondaryButton
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.text
import io.paritytech.polkadotapp.feature_backup_impl.recover.RestoreFailure
import io.paritytech.polkadotapp.feature_backup_impl.recover.model.RecoverOptionsUiState
import io.paritytech.polkadotapp.feature_backup_impl.recover.model.RestoreFailedAction
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun RestoreFailedContent(
    state: RecoverOptionsUiState.Failed,
    onRetry: (PasskeyRetryAction) -> Unit,
    onImportRecoveryPhrase: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(
                vertical = PolkadotTheme.spacings.large,
                horizontal = PolkadotTheme.spacings.mediumIncreased
            ),
        verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small)
    ) {
        RestoreFailedTexts(reason = state.reason)

        VerticalSpacer { mediumIncreased }

        RestoreFailedButtons(state = state, onRetry = onRetry, onImportRecoveryPhrase = onImportRecoveryPhrase)
    }
}

@Composable
private fun RestoreFailedTexts(reason: RestoreFailure) {
    NovaText(
        text = reason.title(),
        style = PolkadotTheme.typography.title.large,
        color = PolkadotTheme.colors.fg.primary
    )
    NovaText(
        text = reason.message(),
        style = PolkadotTheme.typography.body.large,
        color = PolkadotTheme.colors.fg.secondary
    )
}

@Composable
private fun RestoreFailedButtons(
    state: RecoverOptionsUiState.Failed,
    onRetry: (PasskeyRetryAction) -> Unit,
    onImportRecoveryPhrase: () -> Unit,
) {
    val perform: (RestoreFailedAction) -> Unit = { action ->
        when (action) {
            is RestoreFailedAction.Retry -> onRetry(action.action)
            RestoreFailedAction.ImportRecoveryPhrase -> onImportRecoveryPhrase()
        }
    }

    WalletSetupPrimaryButton(
        text = state.mainAction.text(),
        enabled = true,
        loading = false,
        onClick = { perform(state.mainAction) }
    )

    if (state.secondaryAction != null) {
        WalletSetupSecondaryButton(
            text = state.secondaryAction.text(),
            enabled = true,
            onClick = { perform(state.secondaryAction) }
        )
    }
}

@Composable
private fun RestoreFailure.title(): String {
    val titleRes = when (this) {
        RestoreFailure.PASSKEY_NOT_FOUND -> RCommon.string.recover_options_failed_not_found_title
        RestoreFailure.NO_SCREEN_LOCK,
        RestoreFailure.TRANSIENT,
        RestoreFailure.UNAVAILABLE -> RCommon.string.recover_options_failed_title
    }

    return stringResource(titleRes)
}

@Composable
private fun RestoreFailure.message(): String {
    val messageRes = when (this) {
        RestoreFailure.PASSKEY_NOT_FOUND -> RCommon.string.recover_options_failed_not_found_message
        RestoreFailure.NO_SCREEN_LOCK -> RCommon.string.recover_options_failed_no_screen_lock_message
        RestoreFailure.TRANSIENT -> RCommon.string.recover_options_failed_transient_message
        RestoreFailure.UNAVAILABLE -> RCommon.string.recover_options_failed_unavailable_message
    }

    return stringResource(messageRes)
}

@Composable
private fun RestoreFailedAction.text(): String = when (this) {
    is RestoreFailedAction.Retry -> action.text()
    RestoreFailedAction.ImportRecoveryPhrase ->
        stringResource(RCommon.string.create_or_recover_options_recover_phrase_action_title)
}
