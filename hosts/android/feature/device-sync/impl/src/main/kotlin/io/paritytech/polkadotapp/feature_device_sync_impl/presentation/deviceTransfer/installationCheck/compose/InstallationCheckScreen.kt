package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.installationCheck.compose

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun InstallationCheckScreen() {
    PolkadotSurface(
        modifier = Modifier.fillMaxSize(),
        color = PolkadotTheme.colors.bg.surface.main,
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier.size(288.dp),
            contentAlignment = Alignment.BottomCenter,
        ) {
            Image(
                modifier = Modifier.fillMaxSize(),
                imageVector = ImageVector.vectorResource(RCommon.drawable.splash_logo),
                contentDescription = null,
                colorFilter = ColorFilter.tint(PolkadotTheme.colors.fg.primary),
            )
            NovaText(
                modifier = Modifier.padding(bottom = PolkadotTheme.spacings.large),
                text = stringResource(RCommon.string.device_transfer_check_title),
                style = PolkadotTheme.typography.body.large,
                color = PolkadotTheme.colors.fg.secondary,
            )
        }
    }
}

@Preview
@Composable
private fun InstallationCheckScreenPreview() {
    PolkadotTheme {
        InstallationCheckScreen()
    }
}
