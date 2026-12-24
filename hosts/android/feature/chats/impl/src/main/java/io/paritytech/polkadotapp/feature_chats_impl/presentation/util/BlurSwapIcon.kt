package io.paritytech.polkadotapp.feature_chats_impl.presentation.util

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

private val IconSize = 24.dp
private val HiddenBlurRadius = 4.dp
private const val HiddenScale = 0.25f

/** Cross-fades [from] into [to] when [isSwapped] turns true: the leaving icon shrinks and blurs as the other grows into focus. */
@Composable
internal fun BlurSwapIcon(
    from: ImageVector,
    to: ImageVector,
    isSwapped: Boolean,
) {
    val swap = animateFloatAsState(
        targetValue = if (isSwapped) 1f else 0f,
        animationSpec = spring(dampingRatio = Spring.DampingRatioNoBouncy, stiffness = Spring.StiffnessMediumLow),
        label = "iconSwap",
    )

    Box(contentAlignment = Alignment.Center) {
        SwappingIcon(icon = from, swap = swap, isLeaving = true)
        SwappingIcon(icon = to, swap = swap, isLeaving = false)
    }
}

@Composable
private fun SwappingIcon(icon: ImageVector, swap: State<Float>, isLeaving: Boolean) {
    Box(
        modifier = Modifier
            // Room around the icon for the blur to spread into, which the layer would otherwise cut off.
            .requiredSize(IconSize + HiddenBlurRadius * 4)
            .graphicsLayer {
                val shown = if (isLeaving) 1f - swap.value else swap.value
                val radius = lerp(HiddenBlurRadius.toPx(), 0f, shown)

                alpha = shown
                scaleX = lerp(HiddenScale, 1f, shown)
                scaleY = scaleX
                // Blur only applies from Android 12; older devices keep the fade and scale.
                renderEffect = if (radius > 0f && shown > 0f) BlurEffect(radius, radius, TileMode.Decal) else null
            },
        contentAlignment = Alignment.Center,
    ) {
        NovaIcon(imageVector = icon, tint = PolkadotTheme.colors.fg.primary)
    }
}
