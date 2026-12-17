package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.compose.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.CloudOutlined
import io.paritytech.polkadotapp.design.components.icon.vectors.Lock
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuList
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListItem
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListScope
import io.paritytech.polkadotapp.design.components.progress.NovaCircularProgressIndicator
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusKind
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.PasskeyCheckUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.common.Chevron
import io.paritytech.polkadotapp.common.R as RCommon

private val ROW_ICON_SIZE = 20.dp
private val PROGRESS_STROKE = 2.dp

@Composable
fun BackupStatusContent(
    state: BackupStatusUiState,
    onCheckPasskey: () -> Unit,
    onSecretPhraseAction: () -> Unit,
    onRestoredBalanceWhyClick: () -> Unit,
    onRestoredBalanceCloseClick: () -> Unit,
    onRestoredBalanceUpdateClick: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = PolkadotTheme.spacings.large)
    ) {
        VerticalSpacer { large }

        state.restoredBalance?.let { restoredBalance ->
            BalanceRestoredWidget(
                modifier = Modifier.fillMaxWidth(),
                onWhyClick = onRestoredBalanceWhyClick,
                onCloseClick = onRestoredBalanceCloseClick,
                onUpdateClick = onRestoredBalanceUpdateClick,
                isInProgress = restoredBalance.isInProgress
            )

            VerticalSpacer { large }
        }

        PolkadotMenuList(headerText = stringResource(RCommon.string.settings_backup_recovery)) {
            BackupMenuItem(
                icon = NovaIcons.Lock,
                title = stringResource(RCommon.string.settings_backup_secret_phrase),
                description = null,
                trailing = { Chevron() },
                onClick = onSecretPhraseAction
            )

            BackupMenuItem(
                icon = NovaIcons.CloudOutlined,
                title = stringResource(RCommon.string.settings_backup_cloud),
                description = cloudBackupNote(state),
                trailing = { CloudBackupTrailing(state) },
                onClick = onCheckPasskey.takeIf { state.passkeyCheck is PasskeyCheckUiState.Available }
            )
        }
    }
}

@Composable
private fun PolkadotMenuListScope.BackupMenuItem(
    icon: ImageVector,
    title: String,
    description: String?,
    trailing: @Composable () -> Unit,
    onClick: (() -> Unit)?
) {
    PolkadotMenuListItem(
        leading = {
            NovaIcon(
                modifier = Modifier
                    .size(ROW_ICON_SIZE)
                    .align(Alignment.Center),
                imageVector = icon,
                tint = PolkadotTheme.colors.fg.secondary
            )
        },
        title = {
            NovaText(
                text = title,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        },
        description = description?.let {
            {
                NovaText(
                    text = it,
                    style = PolkadotTheme.typography.body.medium,
                    color = PolkadotTheme.colors.fg.secondary
                )
            }
        },
        trailing = trailing,
        onClick = onClick
    )
}

@Composable
private fun CloudBackupTrailing(state: BackupStatusUiState) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (state.passkeyCheck is PasskeyCheckUiState.Checking) {
            NovaCircularProgressIndicator(modifier = Modifier.size(ROW_ICON_SIZE), strokeWidth = PROGRESS_STROKE)
        } else {
            NovaText(
                text = stringResource(cloudBackupLabelRes(state.status)),
                style = PolkadotTheme.typography.body.mediumEmphasized,
                color = PolkadotTheme.colors.fg.secondary
            )
        }

        if (state.passkeyCheck is PasskeyCheckUiState.Available) {
            Chevron()
        }
    }
}

@Composable
private fun cloudBackupNote(state: BackupStatusUiState): String? {
    val lastCheckedText = (state.passkeyCheck as? PasskeyCheckUiState.Available)?.lastCheckedText

    return when {
        state.status == BackupStatusKind.PASSKEY_MISSING ->
            stringResource(RCommon.string.settings_backup_passkey_missing_note)
        lastCheckedText != null ->
            stringResource(RCommon.string.settings_backup_passkey_last_checked, lastCheckedText)
        else -> null
    }
}

private fun cloudBackupLabelRes(status: BackupStatusKind): Int = when (status) {
    BackupStatusKind.BACKED_UP_WITH_PASSKEY -> RCommon.string.settings_backup_cloud_on
    else -> RCommon.string.settings_backup_cloud_off
}
