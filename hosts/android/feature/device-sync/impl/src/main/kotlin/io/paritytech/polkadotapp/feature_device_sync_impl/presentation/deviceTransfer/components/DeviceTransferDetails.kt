package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.CheckCircleOutlined
import io.paritytech.polkadotapp.design.components.progress.NovaCircularProgressIndicator
import io.paritytech.polkadotapp.design.components.progress.NovaLinearProgressIndicator
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import kotlin.math.roundToInt
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun DeviceTransferDeviceCard(
    model: String,
    detail: String,
    color: Color = PolkadotTheme.colors.bg.surface.container,
) {
    PolkadotSurface(
        modifier = Modifier.fillMaxWidth(),
        shape = PolkadotTheme.shapes.large,
        color = color,
    ) {
        Row(
            modifier = Modifier.padding(PolkadotTheme.spacings.mediumIncreased),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.mediumIncreased),
        ) {
            PolkadotSurface(
                modifier = Modifier.size(44.dp),
                shape = PolkadotTheme.shapes.full,
                color = PolkadotTheme.colors.bg.surface.nested,
            ) {
                Box(contentAlignment = Alignment.Center) {
                    DeviceTransferPhoneGlyph(
                        width = 22.dp,
                        height = 40.dp,
                        color = PolkadotTheme.colors.fg.primary,
                    )
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.extraTiny)) {
                NovaText(
                    text = model,
                    style = PolkadotTheme.typography.body.mediumEmphasized,
                    color = PolkadotTheme.colors.fg.primary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                NovaText(
                    text = detail,
                    style = PolkadotTheme.typography.body.small,
                    color = PolkadotTheme.colors.fg.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
fun DeviceTransferWaitingRow(text: String) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
    ) {
        NovaCircularProgressIndicator(
            modifier = Modifier.size(20.dp),
            color = PolkadotTheme.colors.fg.secondary,
            strokeWidth = 2.dp,
        )
        NovaText(
            text = text,
            style = PolkadotTheme.typography.body.medium,
            color = PolkadotTheme.colors.fg.secondary,
        )
    }
}

@Composable
fun DeviceTransferDoneRow(text: String) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
    ) {
        NovaIcon(
            modifier = Modifier.size(20.dp),
            imageVector = NovaIcons.CheckCircleOutlined,
            tint = PolkadotTheme.colors.fg.success,
        )
        NovaText(
            text = text,
            style = PolkadotTheme.typography.body.medium,
            color = PolkadotTheme.colors.fg.primary,
        )
    }
}

@Composable
fun DeviceTransferProgressBar(
    label: String?,
    fraction: Float,
    detail: String?,
) {
    val boundedFraction = fraction.coerceIn(0f, 1f)

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.extraMedium),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            NovaText(
                modifier = Modifier.weight(1f),
                text = label.orEmpty(),
                style = PolkadotTheme.typography.body.mediumEmphasized,
                color = PolkadotTheme.colors.fg.primary,
            )
            NovaText(
                text = stringResource(RCommon.string.device_transfer_progress_percent, (boundedFraction * 100).roundToInt()),
                style = PolkadotTheme.typography.body.mediumEmphasized,
                color = PolkadotTheme.colors.fg.secondary,
            )
        }

        NovaLinearProgressIndicator(
            progress = boundedFraction,
            modifier = Modifier.fillMaxWidth(),
            color = PolkadotTheme.colors.bg.action.primary,
            trackColor = PolkadotTheme.colors.bg.surface.container,
            thickness = 8.dp,
        )

        detail?.let {
            NovaText(
                text = it,
                style = PolkadotTheme.typography.body.small,
                color = PolkadotTheme.colors.fg.secondary,
            )
        }
    }
}

@Preview
@Composable
private fun DeviceTransferDetailsPreview() {
    PolkadotTheme {
        Column(verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.large)) {
            DeviceTransferDeviceCard(model = "iPhone 15", detail = "iOS 26.0 · active now")
            DeviceTransferWaitingRow(text = "Waiting for your old phone…")
            DeviceTransferDoneRow(text = "Chats & contacts")
            DeviceTransferProgressBar(label = "Files", fraction = 0.64f, detail = "1.2 GB of 1.9 GB")
        }
    }
}
