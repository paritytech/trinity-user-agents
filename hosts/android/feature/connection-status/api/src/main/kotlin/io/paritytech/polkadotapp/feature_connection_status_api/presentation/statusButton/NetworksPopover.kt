package io.paritytech.polkadotapp.feature_connection_status_api.presentation.statusButton

import android.animation.ValueAnimator
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import io.paritytech.polkadotapp.design.components.docklet.LocalDockletPalette
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.idBar.IdBarMenu
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.components.idBar.IdBarMotion
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.imageVector
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicatorsModel
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.nameRes
import io.paritytech.polkadotapp.common.R as RCommon

private const val EMPTY_BAR_ALPHA = 0.3f
private const val PROBLEM_MAX_LINES = 2

@Composable
internal fun NetworksPopover(
    expanded: Boolean,
    model: ChainHealthIndicatorsModel,
    onDismissRequest: () -> Unit,
) {
    val state = remember(model) { NetworksPopoverModel.from(model) }

    IdBarMenu(
        expanded = expanded,
        onDismissRequest = onDismissRequest,
        width = IdBarMetrics.PopoverWidth,
    ) {
        NovaText(
            modifier = Modifier
                .padding(horizontal = PolkadotTheme.spacings.mediumIncreased, vertical = PolkadotTheme.spacings.small)
                .semantics { heading() },
            text = stringResource(RCommon.string.id_bar_networks),
            style = PolkadotTheme.typography.title.tiny,
            color = PolkadotTheme.colors.fg.secondary,
        )

        state.rows.forEach { row -> NetworkRowItem(row = row) }
    }
}

@Composable
private fun NetworkRowItem(row: NetworkRow) {
    val problem = row.problem
    val glass = LocalDockletPalette.current.glassFill.compositeOver(PolkadotTheme.colors.bg.surface.main)
    val tint = row.state.colour()
    val textColour = if (problem == null) {
        PolkadotTheme.colors.fg.primary
    } else {
        IdBarMetrics.mixForContrast(color = tint, toward = PolkadotTheme.colors.fg.primary, background = glass)
    }
    val iconColour = if (problem == null) PolkadotTheme.colors.fg.secondary else textColour
    val name = stringResource(row.row.nameRes())
    val description = problem?.let {
        stringResource(RCommon.string.chain_health_indicator_description, name, stringResource(it.labelRes))
    } ?: name

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = NetworksPopoverModel.rowMinHeight(hasProblem = problem != null))
            .padding(horizontal = PolkadotTheme.spacings.mediumIncreased)
            .clearAndSetSemantics { contentDescription = description },
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        NovaIcon(
            modifier = Modifier.size(IdBarMetrics.PopoverIconSize),
            imageVector = row.row.imageVector(),
            tint = iconColour,
        )

        Column(modifier = Modifier.weight(1f)) {
            NovaText(
                text = name,
                style = PolkadotTheme.typography.body.medium,
                color = textColour,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )

            if (problem != null) {
                NovaText(
                    modifier = Modifier.padding(end = IdBarMetrics.PopoverLineEndGap),
                    text = stringResource(problem.labelRes),
                    style = PolkadotTheme.typography.body.small,
                    color = textColour,
                    maxLines = PROBLEM_MAX_LINES,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }

        SignalBarsIndicator(bars = row.bars, colour = if (problem == null) iconColour else tint)
    }
}

@Composable
@ReadOnlyComposable
internal fun NetworkState.colour(): Color = when (this) {
    NetworkState.Fine -> PolkadotTheme.colors.fg.primary
    NetworkState.Slow -> PolkadotTheme.colors.fg.warning
    NetworkState.Offline -> PolkadotTheme.colors.fg.error
    NetworkState.Connecting -> PolkadotTheme.colors.fg.secondary
}

@Composable
internal fun SignalBarsIndicator(bars: SignalBars, colour: Color) {
    val litCount = if (bars.filling) rememberFillingBars() else { { bars.lit } }

    Canvas(
        modifier = Modifier
            .width(IdBarMetrics.PopoverIndicatorWidth)
            .height(IdBarMetrics.SignalBarsHeight),
    ) {
        val barWidth = IdBarMetrics.SignalBarWidth.toPx()
        val spacing = (size.width - barWidth * SIGNAL_BAR_COUNT) / (SIGNAL_BAR_COUNT - 1)
        val radius = CornerRadius(barWidth / 2)
        val lit = litCount()
        repeat(SIGNAL_BAR_COUNT) { index ->
            val barHeight = size.height * (index + 1) / SIGNAL_BAR_COUNT
            drawRoundRect(
                color = if (index < lit) colour else colour.copy(alpha = EMPTY_BAR_ALPHA),
                topLeft = Offset(index * (barWidth + spacing), size.height - barHeight),
                size = Size(barWidth, barHeight),
                cornerRadius = radius,
            )
        }
    }
}

@Composable
private fun rememberFillingBars(): () -> Int =
    if (ValueAnimator.areAnimatorsEnabled()) {
        val elapsed = rememberInfiniteTransition(label = "signalBars").animateFloat(
            initialValue = 0f,
            targetValue = IdBarMotion.SIGNAL_CYCLE_MILLIS.toFloat(),
            animationSpec = infiniteRepeatable(tween(IdBarMotion.SIGNAL_CYCLE_MILLIS, easing = LinearEasing)),
            label = "signalBarsElapsed",
        )
        val litBars = remember {
            derivedStateOf { IdBarMotion.litSignalBars(elapsed.value.toInt(), SIGNAL_BAR_COUNT) }
        }
        val readLitBars: () -> Int = { litBars.value }
        readLitBars
    } else {
        { 0 }
    }
