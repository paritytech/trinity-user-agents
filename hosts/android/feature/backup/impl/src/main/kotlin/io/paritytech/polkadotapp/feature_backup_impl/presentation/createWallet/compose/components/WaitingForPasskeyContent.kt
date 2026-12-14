package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose.components

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonColors
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.DottedPasskey
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun WaitingForPasskeyContent(onBackClick: () -> Unit) {
    CreateWalletScaffold(onBackClick = onBackClick) {
        PasskeyHeader(
            illustration = NovaIcons.DottedPasskey,
            isIllustrationPulsing = true,
            title = stringResource(RCommon.string.create_wallet_waiting_title),
            description = stringResource(RCommon.string.create_wallet_waiting_description)
        )

        PolkadotTextButton(
            modifier = Modifier.fillMaxWidth(),
            text = stringResource(RCommon.string.create_wallet_waiting_action),
            style = rememberWaitingButtonStyle(),
            enabled = false,
            onClick = {}
        )
    }
}

// The mockup keeps the primary fill while waiting and only dims the label, unlike the DS disabled style.
@Composable
private fun rememberWaitingButtonStyle(): PolkadotButtonStyle {
    val containerColor = PolkadotTheme.colors.bg.action.primary
    val labelColor = PolkadotTheme.colors.fg.secondaryInverted

    return remember(containerColor, labelColor) {
        val containerBrush = SolidColor(containerColor)
        val colors = PolkadotButtonColors(
            containerBrush = containerBrush,
            contentColor = labelColor,
            disabledContainerBrush = containerBrush,
            disabledContentColor = labelColor
        )

        WaitingButtonStyle(colors = colors, rippleColor = labelColor)
    }
}

@Immutable
private data class WaitingButtonStyle(
    override val colors: PolkadotButtonColors,
    override val rippleColor: Color,
) : PolkadotButtonStyle
