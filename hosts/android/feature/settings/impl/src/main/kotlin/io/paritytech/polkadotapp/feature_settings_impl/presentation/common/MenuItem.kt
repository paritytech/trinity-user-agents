package io.paritytech.polkadotapp.feature_settings_impl.presentation.common

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.compound.NovaSwitch
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.AlertOutlined
import io.paritytech.polkadotapp.design.components.icon.vectors.ArrowRight
import io.paritytech.polkadotapp.design.components.icon.vectors.CloudOutlined
import io.paritytech.polkadotapp.design.components.icon.vectors.ShieldCheck
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListItem
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListScope
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinageAccountBackupStatus
import io.paritytech.polkadotapp.feature_settings_impl.presentation.main.BackupRowTone
import io.paritytech.polkadotapp.feature_settings_impl.presentation.main.BackupRowUiState
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun PolkadotMenuListScope.SettingsMenuItem(
    onClick: () -> Unit,
    title: String,
    icon: ImageVector? = null,
    label: String? = null
) {
    SettingsMenuRow(
        title = title,
        icon = icon,
        trailing = { MenuValueChevron(label) },
        onClick = onClick
    )
}

@Composable
fun PolkadotMenuListScope.SettingsSwitchMenuItem(
    title: String,
    icon: ImageVector,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit
) {
    SettingsMenuRow(
        title = title,
        icon = icon,
        trailing = { NovaSwitch(checked = checked, onCheckedChange = onCheckedChange) },
        onClick = { onCheckedChange(!checked) }
    )
}

@Composable
private fun PolkadotMenuListScope.SettingsMenuRow(
    title: String,
    icon: ImageVector?,
    trailing: @Composable () -> Unit,
    onClick: () -> Unit
) {
    PolkadotMenuListItem(
        leading = icon?.let {
            {
                NovaIcon(
                    modifier = Modifier
                        .size(20.dp)
                        .align(Alignment.Center),
                    imageVector = it,
                    tint = PolkadotTheme.colors.fg.secondary
                )
            }
        },
        title = {
            NovaText(
                text = title,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        },
        trailing = trailing,
        onClick = onClick
    )
}

@Composable
fun PolkadotMenuListScope.BackupSettingsMenuItem(
    onClick: () -> Unit,
    row: BackupRowUiState?
) {
    PolkadotMenuListItem(
        modifier = Modifier.testTag(SettingsTestTags.BACKUP_BUTTON),
        leading = {
            NovaIcon(
                modifier = Modifier
                    .size(20.dp)
                    .align(Alignment.Center),
                imageVector = NovaIcons.CloudOutlined,
                tint = PolkadotTheme.colors.fg.secondary
            )
        },
        title = {
            NovaText(
                text = stringResource(RCommon.string.settings_backup),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        },
        description = { row?.let { BackupRowDescription(row = it) } },
        trailing = {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small)
            ) {
                if (row?.tone == BackupRowTone.WARNING) {
                    NovaIcon(
                        modifier = Modifier
                            .size(20.dp),
                        imageVector = NovaIcons.AlertOutlined,
                        tint = PolkadotTheme.colors.fg.warning
                    )
                }

                Chevron()
            }
        },
        onClick = onClick
    )
}

@Composable
private fun BackupRowDescription(row: BackupRowUiState) {
    NovaText(
        text = stringResource(row.textRes()),
        color = row.tone.color()
    )
}

@StringRes
private fun BackupRowUiState.textRes(): Int = when (this) {
    BackupRowUiState.BACKED_UP_WITH_PASSKEY -> RCommon.string.settings_backup_row_passkey
    BackupRowUiState.PASSKEY_NOT_FOUND -> RCommon.string.settings_backup_row_passkey_not_found
    BackupRowUiState.BACKED_UP_WITH_PHRASE -> RCommon.string.settings_backup_row_phrase
    BackupRowUiState.IMPORTED_PHRASE -> RCommon.string.settings_backup_row_imported_phrase
    BackupRowUiState.RESTORED_BALANCE_PENDING -> RCommon.string.settings_backup_row_restored_balance
}

@Composable
private fun BackupRowTone.color(): Color = when (this) {
    BackupRowTone.OK -> PolkadotTheme.colors.fg.success
    BackupRowTone.WARNING -> PolkadotTheme.colors.fg.warning
    BackupRowTone.NEUTRAL -> PolkadotTheme.colors.fg.secondary
}

@Composable
fun PolkadotMenuListScope.PaymentsBackupSettingsMenuItem(status: CoinageAccountBackupStatus) {
    PolkadotMenuListItem(
        leading = {
            NovaIcon(
                modifier = Modifier
                    .size(20.dp)
                    .align(Alignment.Center),
                imageVector = NovaIcons.ShieldCheck,
                tint = PolkadotTheme.colors.fg.secondary
            )
        },
        title = {
            NovaText(
                text = stringResource(RCommon.string.settings_payments_backup),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        },
        trailing = { MenuValue(stringResource(status.labelRes())) },
        onClick = null
    )
}

@StringRes
private fun CoinageAccountBackupStatus.labelRes(): Int = when (this) {
    CoinageAccountBackupStatus.Registering -> RCommon.string.settings_payments_backup_in_progress
    CoinageAccountBackupStatus.Delayed -> RCommon.string.settings_payments_backup_delayed
    CoinageAccountBackupStatus.Completed -> RCommon.string.settings_payments_backup_done
}

@Composable
private fun MenuValueChevron(label: String?) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
        verticalAlignment = Alignment.CenterVertically
    ) {
        label?.let { MenuValue(it) }
        Chevron()
    }
}

@Composable
private fun MenuValue(label: String) {
    NovaText(
        text = label,
        style = PolkadotTheme.typography.body.mediumEmphasized,
        color = PolkadotTheme.colors.fg.secondary
    )
}

@Composable
internal fun Chevron() {
    NovaIcon(
        modifier = Modifier
            .size(20.dp),
        imageVector = NovaIcons.ArrowRight,
        tint = PolkadotTheme.colors.fg.secondary
    )
}
