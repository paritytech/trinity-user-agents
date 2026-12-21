package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.ArrowRight
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.icons.PhoneOutline

private const val OLD_PHONE_ALPHA = 0.4f
private const val CHEVRON_COUNT = 3

@Composable
fun DeviceTransferIllustration() {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.mediumIncreased),
    ) {
        DeviceTransferPhoneGlyph(
            width = 56.dp,
            height = 100.dp,
            color = PolkadotTheme.colors.fg.primary.copy(alpha = OLD_PHONE_ALPHA),
        )

        Row(horizontalArrangement = Arrangement.spacedBy((-12).dp)) {
            repeat(CHEVRON_COUNT) { index ->
                NovaIcon(
                    modifier = Modifier.size(24.dp),
                    imageVector = NovaIcons.ArrowRight,
                    tint = PolkadotTheme.colors.fg.primary.copy(alpha = chevronAlpha(index)),
                )
            }
        }

        DeviceTransferPhoneGlyph(
            width = 56.dp,
            height = 100.dp,
            color = PolkadotTheme.colors.fg.primary,
        )
    }
}

@Composable
fun DeviceTransferPhoneGlyph(
    width: Dp,
    height: Dp,
    color: Color,
) {
    NovaIcon(
        modifier = Modifier.size(width = width, height = height),
        imageVector = PhoneOutline,
        tint = color,
    )
}

@Composable
fun DeviceTransferStatusIcon(
    imageVector: ImageVector,
    tint: Color,
) {
    NovaIcon(
        modifier = Modifier.size(56.dp),
        imageVector = imageVector,
        tint = tint,
    )
}

private fun chevronAlpha(index: Int): Float {
    return OLD_PHONE_ALPHA + (1 - OLD_PHONE_ALPHA) * index / (CHEVRON_COUNT - 1)
}

@Preview
@Composable
private fun DeviceTransferIllustrationPreview() {
    PolkadotTheme {
        DeviceTransferIllustration()
    }
}
