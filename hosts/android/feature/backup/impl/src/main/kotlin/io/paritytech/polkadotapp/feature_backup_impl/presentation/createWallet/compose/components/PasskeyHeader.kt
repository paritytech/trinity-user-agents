package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose.components

import androidx.compose.animation.core.InfiniteRepeatableSpec
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.vector.ImageVector
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.WalletSetupTexts

private const val PULSE_MIN_ALPHA = 0.3f
private const val PULSE_HALF_PERIOD_MILLIS = 900
private val PULSE_SPEC: InfiniteRepeatableSpec<Float> = infiniteRepeatable(
    animation = tween(durationMillis = PULSE_HALF_PERIOD_MILLIS),
    repeatMode = RepeatMode.Reverse
)

@Composable
fun PasskeyHeader(illustration: ImageVector, isIllustrationPulsing: Boolean, title: String, description: String) {
    PasskeyIllustration(illustration = illustration, isPulsing = isIllustrationPulsing)

    VerticalSpacer { large }

    WalletSetupTexts(title = title, description = description)

    VerticalSpacer { large }
}

@Composable
private fun PasskeyIllustration(illustration: ImageVector, isPulsing: Boolean) {
    val illustrationAlpha = if (isPulsing) pulsingAlpha() else 1f

    NovaIcon(
        modifier = Modifier.alpha(illustrationAlpha),
        imageVector = illustration,
        tint = PolkadotTheme.colors.fg.primary
    )
}

@Composable
private fun pulsingAlpha(): Float {
    val transition = rememberInfiniteTransition(label = "PasskeyIllustrationPulse")
    val alpha by transition.animateFloat(
        initialValue = 1f,
        targetValue = PULSE_MIN_ALPHA,
        animationSpec = PULSE_SPEC,
        label = "PasskeyIllustrationAlpha"
    )

    return alpha
}
