package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.compose.components

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.ShieldCheck
import io.paritytech.polkadotapp.design.components.icon.vectors.ShieldOutlined
import io.paritytech.polkadotapp.design.components.icon.vectors.WarningFilled
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusKind
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.PasskeyCheckUiState
import io.paritytech.polkadotapp.common.R as RCommon

private val STATUS_ICON_SIZE = 56.dp

@Composable
fun BackupStatusContent(
    state: BackupStatusUiState,
    onCheckPasskey: () -> Unit,
    onSecretPhraseAction: () -> Unit,
    onRestoredBalanceWhyClick: () -> Unit,
    onRestoredBalanceCloseClick: () -> Unit,
    onRestoredBalanceUpdateClick: () -> Unit,
) {
    BackupStatusStateContent(
        topContent = {
            state.restoredBalance?.let { restoredBalance ->
                BalanceRestoredWidget(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(PolkadotTheme.spacings.large),
                    onWhyClick = onRestoredBalanceWhyClick,
                    onCloseClick = onRestoredBalanceCloseClick,
                    onUpdateClick = onRestoredBalanceUpdateClick,
                    isInProgress = restoredBalance.isInProgress
                )
            }
        },
        image = { StatusIcon(state.status) },
        header = stringResource(state.status.headerRes()),
        description = stringResource(state.status.descriptionRes()),
        note = statusNote(state),
        footerContent = {
            BackupStatusActions(
                state = state,
                onCheckPasskey = onCheckPasskey,
                onSecretPhraseAction = onSecretPhraseAction
            )
        }
    )
}

@Composable
private fun BackupStatusActions(
    state: BackupStatusUiState,
    onCheckPasskey: () -> Unit,
    onSecretPhraseAction: () -> Unit,
) {
    if (state.passkeyCheck !is PasskeyCheckUiState.Hidden) {
        CheckPasskeyButton(isChecking = state.passkeyCheck is PasskeyCheckUiState.Checking, onClick = onCheckPasskey)
    }

    PolkadotTextButton(
        modifier = Modifier.fillMaxWidth(),
        text = stringResource(RCommon.string.settings_backup_secret_phrase_action),
        style = recoveryPhraseButtonStyle(state.status),
        onClick = onSecretPhraseAction
    )
}

@Composable
private fun CheckPasskeyButton(isChecking: Boolean, onClick: () -> Unit) {
    PolkadotTextButton(
        modifier = Modifier.fillMaxWidth(),
        text = stringResource(RCommon.string.settings_backup_check_passkey_action),
        style = PolkadotButtonStyle.secondary(),
        loading = isChecking,
        onClick = onClick
    )
}

@Composable
private fun StatusIcon(status: BackupStatusKind) {
    NovaIcon(
        modifier = Modifier.size(STATUS_ICON_SIZE),
        imageVector = status.icon(),
        tint = status.iconTint()
    )
}

@Composable
private fun statusNote(state: BackupStatusUiState): String? {
    val lastCheckedText = (state.passkeyCheck as? PasskeyCheckUiState.Available)?.lastCheckedText

    return when {
        state.status == BackupStatusKind.PASSKEY_MISSING ->
            stringResource(RCommon.string.settings_backup_passkey_missing_note)
        lastCheckedText != null ->
            stringResource(RCommon.string.settings_backup_passkey_last_checked, lastCheckedText)
        else -> null
    }
}

@Composable
private fun recoveryPhraseButtonStyle(status: BackupStatusKind): PolkadotButtonStyle = when (status) {
    BackupStatusKind.PASSKEY_MISSING -> PolkadotButtonStyle.primary()
    else -> PolkadotButtonStyle.secondary()
}

@Composable
private fun BackupStatusKind.iconTint(): Color = when (this) {
    BackupStatusKind.PASSKEY_MISSING -> PolkadotTheme.colors.fg.warning
    else -> PolkadotTheme.colors.fg.primary
}

private fun BackupStatusKind.icon(): ImageVector = when (this) {
    BackupStatusKind.BACKED_UP_WITH_PASSKEY -> NovaIcons.ShieldCheck
    BackupStatusKind.BACKED_UP_WITH_PHRASE -> NovaIcons.ShieldCheck
    BackupStatusKind.PASSKEY_MISSING -> NovaIcons.WarningFilled
    BackupStatusKind.IMPORTED_PHRASE -> NovaIcons.ShieldOutlined
}

@StringRes
private fun BackupStatusKind.headerRes(): Int = when (this) {
    BackupStatusKind.BACKED_UP_WITH_PASSKEY -> RCommon.string.settings_backup_passkey_header
    BackupStatusKind.BACKED_UP_WITH_PHRASE -> RCommon.string.settings_backup_phrase_header
    BackupStatusKind.PASSKEY_MISSING -> RCommon.string.settings_backup_passkey_missing_header
    BackupStatusKind.IMPORTED_PHRASE -> RCommon.string.settings_backup_imported_phrase_header
}

@StringRes
private fun BackupStatusKind.descriptionRes(): Int = when (this) {
    BackupStatusKind.BACKED_UP_WITH_PASSKEY -> RCommon.string.settings_backup_passkey_description
    BackupStatusKind.BACKED_UP_WITH_PHRASE -> RCommon.string.settings_backup_phrase_description
    BackupStatusKind.PASSKEY_MISSING -> RCommon.string.settings_backup_passkey_missing_description
    BackupStatusKind.IMPORTED_PHRASE -> RCommon.string.settings_backup_imported_phrase_description
}
