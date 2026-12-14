package io.paritytech.polkadotapp.feature_products_impl.presentation.funding.compose.components

import android.content.res.Resources
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.common.presentation.formatters.time.LocalTimeFormatter
import io.paritytech.polkadotapp.common.presentation.formatters.time.TimeFormatter
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.Check
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingDotState
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingLivePart
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingTimeline
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingTimelineUi
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.fundingLiveParts
import uniffi.truapi.FundingDetail
import kotlin.time.Instant
import io.paritytech.polkadotapp.common.R as RCommon

private val MILESTONE_SIZE = 20.dp
private val MILESTONE_ICON_SIZE = 12.dp
private val DOT_SIZE = 8.dp
private val CURRENT_DOT_SIZE = 10.dp
private val LINE_HEIGHT = 3.dp
private val SHIMMER_WIDTH = 36.dp
private const val SHIMMER_MILLIS = 1300
private const val SHIMMER_ALPHA = 0.8f
private const val HALO_ALPHA = 0.5f

@Composable
fun FundingTimelineCard(
    modifier: Modifier = Modifier,
    timeline: FundingTimelineUi,
    band: String?,
    bandWarning: Boolean,
    moving: Boolean,
    charge: () -> Float,
) {
    PolkadotSurface(
        modifier = modifier,
        shape = PolkadotTheme.shapes.large,
        color = PolkadotTheme.colors.bg.surface.nested,
    ) {
        Column {
            PolkadotSurface(
                modifier = Modifier.fillMaxWidth(),
                shape = PolkadotTheme.shapes.large,
                color = PolkadotTheme.colors.bg.surface.container,
            ) {
                FundingTimelineDots(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(
                            horizontal = PolkadotTheme.spacings.mediumIncreased,
                            vertical = PolkadotTheme.spacings.medium,
                        ),
                    timeline = timeline,
                    warning = bandWarning,
                    moving = moving,
                    charge = charge,
                )
            }
            if (band != null) {
                NovaText(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = PolkadotTheme.spacings.medium, vertical = PolkadotTheme.spacings.smallIncreased),
                    text = band,
                    style = PolkadotTheme.typography.body.small,
                    color = if (bandWarning) PolkadotTheme.colors.fg.warning else PolkadotTheme.colors.fg.secondary,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

@Composable
private fun FundingTimelineDots(
    modifier: Modifier = Modifier,
    timeline: FundingTimelineUi,
    warning: Boolean,
    moving: Boolean,
    charge: () -> Float,
) {
    val position = timeline.dots.indexOfFirst { it != FundingDotState.DONE }.takeIf { it >= 0 } ?: timeline.dots.lastIndex
    val current = timeline.dots[position] == FundingDotState.CURRENT
    val line = TimelineLine(
        track = PolkadotTheme.colors.fg.tertiary,
        fill = PolkadotTheme.colors.fg.success,
        head = when {
            warning -> PolkadotTheme.colors.fg.warning
            moving -> PolkadotTheme.colors.fg.success
            else -> PolkadotTheme.colors.fg.primary
        }.takeIf { current },
        shimmer = PolkadotTheme.colors.fg.staticWhite,
    )
    val run = if (moving && current) rememberTimelineRun() else remember { mutableFloatStateOf(0f) }

    Column(modifier = modifier) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .drawWithContent {
                    val pulse = run.value.takeIf { moving && current }
                    drawTimelineLine(line, position, timeline.dots.size, if (current) charge() else 0f, pulse)
                },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            timeline.dots.forEachIndexed { index, state ->
                if (index > 0) Box(modifier = Modifier.weight(1f))
                if (index % FundingTimeline.MILESTONE_GAP == 0) Milestone(state) else Dot(state)
            }
        }
        Row(modifier = Modifier.fillMaxWidth().padding(top = PolkadotTheme.spacings.extraSmall)) {
            timeline.labels.forEachIndexed { index, label ->
                val dot = timeline.dots.getOrNull(index * FundingTimeline.MILESTONE_GAP)
                NovaText(
                    modifier = Modifier.weight(1f),
                    text = stringResource(label),
                    style = PolkadotTheme.typography.caption.medium,
                    color = when {
                        timeline.failedLabel == index -> PolkadotTheme.colors.fg.error
                        dot == FundingDotState.DONE -> PolkadotTheme.colors.fg.success
                        else -> PolkadotTheme.colors.fg.tertiary
                    },
                    textAlign = when (index) {
                        0 -> TextAlign.Start
                        timeline.labels.lastIndex -> TextAlign.End
                        else -> TextAlign.Center
                    },
                    maxLines = 1,
                )
            }
        }
    }
}

@Composable
private fun Milestone(state: FundingDotState) {
    PolkadotSurface(
        modifier = Modifier.size(MILESTONE_SIZE),
        shape = PolkadotTheme.shapes.full,
        color = state.color(),
        contentAlignment = Alignment.Center,
    ) {
        NovaIcon(
            modifier = Modifier.size(MILESTONE_ICON_SIZE),
            imageVector = NovaIcons.Check,
            tint = if (state == FundingDotState.PENDING) PolkadotTheme.colors.fg.secondary else PolkadotTheme.colors.fg.staticWhite,
        )
    }
}

// The dot the session stands at is the line's head, drawn with the line.
@Composable
private fun Dot(state: FundingDotState) {
    val size: Dp = if (state == FundingDotState.FAILED) CURRENT_DOT_SIZE else DOT_SIZE
    val color = if (state == FundingDotState.CURRENT) Color.Transparent else state.color()
    PolkadotSurface(modifier = Modifier.size(size), shape = PolkadotTheme.shapes.full, color = color) {}
}

private class TimelineLine(val track: Color, val fill: Color, val head: Color?, val shimmer: Color)

@Composable
private fun rememberTimelineRun(): State<Float> = rememberInfiniteTransition(label = "fundingTimeline").animateFloat(
    initialValue = 0f,
    targetValue = 1f,
    animationSpec = infiniteRepeatable(animation = tween(SHIMMER_MILLIS, easing = LinearEasing), repeatMode = RepeatMode.Restart),
    label = "fundingTimelineRun",
)

// Points sit evenly between the first and last milestone's centres; the fill ends `charge` of the way past `position`.
private fun ContentDrawScope.drawTimelineLine(line: TimelineLine, position: Int, points: Int, charge: Float, pulse: Float?) {
    val start = MILESTONE_SIZE.toPx() / 2
    val step = (size.width - MILESTONE_SIZE.toPx()) / (points - 1)
    val end = (start + step * (position + charge.coerceIn(0f, 1f))).coerceAtMost(size.width - start)
    val y = size.height / 2
    val stroke = LINE_HEIGHT.toPx()

    drawLine(line.track, Offset(start, y), Offset(size.width - start, y), stroke, StrokeCap.Round)
    drawLine(line.fill, Offset(start, y), Offset(end, y), stroke, StrokeCap.Round)
    if (pulse != null) {
        val width = SHIMMER_WIDTH.toPx()
        val left = start - width + (end - start + width) * pulse
        clipRect(left = start, top = y - stroke / 2, right = end, bottom = y + stroke / 2) {
            drawRect(
                brush = Brush.horizontalGradient(
                    colors = listOf(Color.Transparent, line.shimmer.copy(alpha = SHIMMER_ALPHA), Color.Transparent),
                    startX = left,
                    endX = left + width,
                ),
                topLeft = Offset(left, y - stroke / 2),
                size = Size(width, stroke),
            )
        }
    }
    drawContent()
    line.head?.let { head ->
        val radius = CURRENT_DOT_SIZE.toPx() / 2
        if (pulse != null) drawCircle(head.copy(alpha = HALO_ALPHA * (1f - pulse)), radius * (1f + pulse), Offset(end, y))
        drawCircle(head, radius, Offset(end, y))
    }
}

@Composable
private fun FundingDotState.color(): Color = when (this) {
    FundingDotState.DONE -> PolkadotTheme.colors.fg.success
    FundingDotState.CURRENT -> PolkadotTheme.colors.fg.primary
    FundingDotState.FAILED -> PolkadotTheme.colors.fg.error
    FundingDotState.PENDING -> PolkadotTheme.colors.fg.tertiary
}

@Composable
fun FundingLiveLine(modifier: Modifier = Modifier, detail: FundingDetail?, lastHeardAt: Instant?, now: Instant) {
    val parts = fundingLiveParts(detail, lastHeardAt, now)
    if (parts.isNotEmpty()) {
        val resources = LocalContext.current.resources
        val timeFormatter = LocalTimeFormatter.current
        NovaText(
            modifier = modifier,
            text = parts
                .map { it.resolve(resources, timeFormatter, now) }
                .reduce { line, part -> resources.getString(RCommon.string.funding_live_line_joined, line, part) },
            style = PolkadotTheme.typography.caption.medium,
            color = PolkadotTheme.colors.fg.tertiary,
            textAlign = TextAlign.Center,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

private fun FundingLivePart.resolve(resources: Resources, timeFormatter: TimeFormatter, now: Instant): String = when (this) {
    is FundingLivePart.Res ->
        resources.getString(id, *args.map { (it as? FundingLivePart)?.resolve(resources, timeFormatter, now) ?: it }.toTypedArray())
    is FundingLivePart.Verbatim -> text
    // The day alone with its weekday, else the time today or the day and time, in the device's 12/24-hour setting.
    is FundingLivePart.Moment -> when {
        dayOnly -> timeFormatter.formatDateWithWeekday(at.toEpochMilliseconds(), includeYear = false)
        else -> timeFormatter.formatDayAndTime(at.toEpochMilliseconds(), now.toEpochMilliseconds())
    }
}
