package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.AlertOutlined
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.components.text.PolkadotBulletText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.persistentListOf

@Composable
fun DeviceTransferScreenLayout(
    title: String,
    message: String?,
    header: @Composable () -> Unit,
    details: @Composable ColumnScope.() -> Unit,
    buttons: @Composable ColumnScope.() -> Unit,
) {
    PolkadotSurface(
        modifier = Modifier.fillMaxSize(),
        color = PolkadotTheme.colors.bg.surface.main,
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .systemBarsPadding()
                .padding(bottom = PolkadotTheme.spacings.mediumIncreased),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .padding(horizontal = PolkadotTheme.spacings.large),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.large, Alignment.CenterVertically),
            ) {
                header()
                NovaText(
                    text = title,
                    style = PolkadotTheme.typography.headline.medium,
                    color = PolkadotTheme.colors.fg.primary,
                    textAlign = TextAlign.Center,
                )
                message?.let {
                    NovaText(
                        text = it,
                        style = PolkadotTheme.typography.body.large,
                        color = PolkadotTheme.colors.fg.secondary,
                        textAlign = TextAlign.Center,
                    )
                }
                details()
            }

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = PolkadotTheme.spacings.mediumIncreased)
                    .padding(top = PolkadotTheme.spacings.small),
                verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
                content = buttons,
            )
        }
    }
}

@Composable
fun DeviceTransferConfirmationSheetContent(
    title: String,
    message: String,
    points: ImmutableList<String>,
    confirmText: String,
    dismissText: String,
    isConfirming: Boolean,
    stallReport: @Composable () -> Unit,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(
                start = PolkadotTheme.spacings.mediumIncreased,
                end = PolkadotTheme.spacings.mediumIncreased,
                top = PolkadotTheme.spacings.extraLarge,
                bottom = PolkadotTheme.spacings.large,
            ),
    ) {
        DeviceTransferStatusIcon(imageVector = NovaIcons.AlertOutlined, tint = PolkadotTheme.colors.fg.warning)
        VerticalSpacer { mediumIncreased }
        NovaText(
            text = title,
            style = PolkadotTheme.typography.headline.small,
            color = PolkadotTheme.colors.fg.primary,
        )
        VerticalSpacer { small }
        NovaText(
            text = message,
            style = PolkadotTheme.typography.body.large,
            color = PolkadotTheme.colors.fg.primary,
        )
        if (points.isNotEmpty()) {
            VerticalSpacer { large }
            Column(verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.extraMedium)) {
                points.forEach { point ->
                    PolkadotBulletText(
                        text = point,
                        style = PolkadotTheme.typography.body.medium,
                    )
                }
            }
        }
        VerticalSpacer { large }
        Column(verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.mediumIncreased)) {
            stallReport()
            PolkadotTextButton(
                modifier = Modifier.fillMaxWidth(),
                text = confirmText,
                style = PolkadotButtonStyle.destructive(),
                loading = isConfirming,
                onClick = onConfirm,
            )
            PolkadotTextButton(
                modifier = Modifier.fillMaxWidth(),
                text = dismissText,
                style = PolkadotButtonStyle.tertiary(),
                enabled = !isConfirming,
                onClick = onDismiss,
            )
        }
    }
}

@Preview
@Composable
private fun DeviceTransferScreenLayoutPreview() {
    PolkadotTheme {
        DeviceTransferScreenLayout(
            title = "Move your data to this phone",
            message = "Your account is active on another phone.",
            header = { DeviceTransferIllustration() },
            details = { DeviceTransferWaitingRow(text = "Waiting for your old phone…") },
            buttons = {
                PolkadotTextButton(modifier = Modifier.fillMaxWidth(), text = "Transfer data", onClick = {})
            },
        )
    }
}

@Preview
@Composable
private fun DeviceTransferConfirmationSheetContentPreview() {
    PolkadotTheme {
        DeviceTransferConfirmationSheetContent(
            title = "Activate without transfer?",
            message = "Your data stays on your old phone and can't be moved here later.",
            points = persistentListOf("Chats, contacts and files won't be moved", "You can't transfer data later"),
            confirmText = "Activate this phone",
            dismissText = "Cancel",
            isConfirming = false,
            stallReport = {},
            onConfirm = {},
            onDismiss = {},
        )
    }
}
