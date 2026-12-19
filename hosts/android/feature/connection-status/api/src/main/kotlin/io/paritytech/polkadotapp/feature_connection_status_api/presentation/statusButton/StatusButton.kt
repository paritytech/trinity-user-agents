package io.paritytech.polkadotapp.feature_connection_status_api.presentation.statusButton

import android.animation.ValueAnimator
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.idBar.IdBarCircleButton
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.components.idBar.IdBarMotion
import io.paritytech.polkadotapp.design.components.tooltip.NonFocusablePopupProperties
import io.paritytech.polkadotapp.design.components.tooltip.PolkadotTooltip
import io.paritytech.polkadotapp.design.components.tooltip.PolkadotTooltipContent
import io.paritytech.polkadotapp.design.components.tooltip.TooltipAlignment
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.imageVector
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicatorsModel
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import io.paritytech.polkadotapp.common.R as RCommon

private const val PULSE_MIN_ALPHA = 0.4f
private const val DOT_STEP_IN_DOTS = 1.5f
private const val BOTTOM_DEGREES = 90f
private const val FULL_TURN_DEGREES = 360f

@Composable
fun StatusButton(
    modifier: Modifier = Modifier,
    model: ChainHealthIndicatorsModel,
    tooltipVisible: Boolean,
    onTooltipDismiss: () -> Unit,
) {
    val state = remember(model) { StatusButtonModel.from(model) }
    var popoverOpen by remember { mutableStateOf(false) }

    Box(modifier = modifier) {
        IdBarCircleButton(
            contentDescription = state.label(),
            onClick = {
                if (tooltipVisible) onTooltipDismiss()
                popoverOpen = !popoverOpen
            },
            highlighted = popoverOpen,
        ) {
            StatusRing(state = state)
            StatusCentreGlyph(centre = state.centre)
        }

        NetworksPopover(
            expanded = popoverOpen,
            model = model,
            onDismissRequest = { popoverOpen = false },
        )

        PolkadotTooltip(
            expanded = tooltipVisible,
            onDismiss = onTooltipDismiss,
            arrowVisible = true,
            alignment = TooltipAlignment.Bottom,
            shape = PolkadotTheme.shapes.tiny,
            properties = NonFocusablePopupProperties,
        ) {
            PolkadotTooltipContent(
                title = stringResource(RCommon.string.chain_health_tooltip_title),
                message = stringResource(RCommon.string.chain_health_tooltip_message),
                onDismiss = onTooltipDismiss,
            )
        }
    }
}

@Composable
private fun StatusButtonState.label(): String {
    val problem = worstProblem
    return if (problem == null) {
        stringResource(RCommon.string.id_bar_networks)
    } else {
        val description = stringResource(
            RCommon.string.chain_health_indicator_description,
            stringResource(problem.nameRes),
            stringResource(problem.labelRes),
        )
        stringResource(RCommon.string.id_bar_networks_problem, description)
    }
}

@Composable
private fun StatusRing(state: StatusButtonState) {
    val trackColour = PolkadotTheme.colors.fg.tertiary
    val dotColours = state.dots.map { it.state.colour() }

    Canvas(modifier = Modifier.size(IdBarMetrics.GlyphSize)) {
        val stroke = IdBarMetrics.StatusRingStroke.toPx()
        val dotRadius = IdBarMetrics.StatusDotSize.toPx() / 2
        val radius = (size.minDimension - stroke) / 2
        val dotStep = degreesFor(IdBarMetrics.StatusDotSize.toPx() * DOT_STEP_IN_DOTS, radius)
        val firstDotOffset = dotStep * (dotColours.size - 1) / 2
        // the track stops a clearance short of the outermost dot's edge, not its centre
        val gap = firstDotOffset +
            degreesFor(dotRadius + IdBarMetrics.StatusDotClearance.toPx() + stroke / 2, radius)

        drawArc(
            color = trackColour,
            startAngle = BOTTOM_DEGREES + gap,
            sweepAngle = FULL_TURN_DEGREES - 2 * gap,
            useCenter = false,
            topLeft = Offset(stroke / 2, stroke / 2),
            size = Size(radius * 2, radius * 2),
            style = Stroke(width = stroke, cap = StrokeCap.Round),
        )

        dotColours.forEachIndexed { index, colour ->
            val angle = (BOTTOM_DEGREES + firstDotOffset - dotStep * index) * PI / (FULL_TURN_DEGREES / 2)
            drawCircle(
                color = colour,
                radius = dotRadius,
                center = center + Offset((radius * cos(angle)).toFloat(), (radius * sin(angle)).toFloat()),
            )
        }
    }
}

private fun degreesFor(arcLength: Float, radius: Float): Float =
    (arcLength / radius) * (FULL_TURN_DEGREES / 2) / PI.toFloat()

@Composable
private fun StatusCentreGlyph(centre: StatusCentre) {
    when (centre) {
        StatusCentre.Empty -> Unit
        is StatusCentre.Network -> NovaIcon(
            modifier = Modifier
                .size(IdBarMetrics.StatusGlyphSize)
                .pulseWhile(centre.state == NetworkState.Connecting),
            imageVector = centre.row.imageVector(),
            tint = centre.state.colour(),
        )
        is StatusCentre.Several -> when (centre.state) {
            NetworkState.Connecting -> SignalBarsIndicator(
                bars = SignalBars(lit = 0, filling = true),
                colour = centre.state.colour(),
            )
            NetworkState.Fine -> Unit
            NetworkState.Slow,
            NetworkState.Offline,
            -> NovaIcon(
                modifier = Modifier.size(IdBarMetrics.StatusGlyphSize),
                imageVector = if (centre.state == NetworkState.Slow) StatusGlyphs.Slow else StatusGlyphs.Offline,
                tint = centre.state.colour(),
            )
        }
    }
}

@Composable
private fun Modifier.pulseWhile(active: Boolean): Modifier =
    if (active && ValueAnimator.areAnimatorsEnabled()) {
        val alpha by rememberInfiniteTransition(label = "connectingPulse").animateFloat(
            initialValue = 1f,
            targetValue = PULSE_MIN_ALPHA,
            animationSpec = infiniteRepeatable(
                animation = tween(IdBarMotion.SIGNAL_CYCLE_MILLIS / 2, easing = LinearEasing),
                repeatMode = RepeatMode.Reverse,
            ),
            label = "connectingPulseAlpha",
        )
        graphicsLayer { this.alpha = alpha }
    } else {
        this
    }
