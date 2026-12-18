package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.compose

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.ArrowRightShaft
import io.paritytech.polkadotapp.design.components.progress.NovaCircularProgressIndicator
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import io.paritytech.polkadotapp.common.R as RCommon

private val PressEasing = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)
private const val PRESSED_SCALE = 0.92f
private const val DISABLED_ALPHA = 0.3f
private const val PRESS_SHOWN_MILLIS = 120L

/** Sinks a little while held, the arrow nudging forward; a disabled one only fades. A busy one spins in place. */
@Composable
internal fun ContinueButton(
    enabled: Boolean,
    busy: Boolean,
    ink: Color,
    paper: Color,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val held = pressed && enabled
    val scale by animateFloatAsState(if (held) PRESSED_SCALE else 1f, tween(150, easing = PressEasing), label = "scale")
    val nudge by animateDpAsState(if (held) 3.dp else 0.dp, tween(250, easing = PressEasing), label = "nudge")
    val alpha by animateFloatAsState(if (enabled || busy) 1f else DISABLED_ALPHA, tween(200), label = "alpha")
    val scope = rememberCoroutineScope()

    Box(
        modifier = modifier
            .size(64.dp)
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
                this.alpha = alpha
            }
            .clip(CircleShape)
            .background(ink)
            .clickable(
                interactionSource = interactionSource,
                indication = null,
                enabled = enabled,
                role = Role.Button,
                onClickLabel = stringResource(RCommon.string.minimal_onboarding_continue)
            ) {
                // a quick tap still shows the press before the next screen comes
                scope.launch {
                    delay(PRESS_SHOWN_MILLIS)
                    onClick()
                }
            },
        contentAlignment = Alignment.Center
    ) {
        if (busy) {
            NovaCircularProgressIndicator(
                modifier = Modifier.size(24.dp),
                color = paper,
                strokeWidth = 2.dp,
                trackColor = Color.Transparent,
            )
        } else {
            NovaIcon(
                imageVector = NovaIcons.ArrowRightShaft,
                contentDescription = stringResource(RCommon.string.minimal_onboarding_continue),
                tint = paper,
                modifier = Modifier
                    .offset(x = nudge)
                    .size(26.dp)
            )
        }
    }
}
