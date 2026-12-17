package io.paritytech.polkadotapp.design.components.progress

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

const val SHIMMER_HIGHLIGHT_MILLIS = 1300
private const val HIGHLIGHT_CENTER_ALPHA = 0.8f
private const val HIGHLIGHT_MID_ALPHA = 0.4f
private const val SHIMMER_OFFSET_START = -1000f
private const val SHIMMER_OFFSET_SPAN = 3000f

@Composable
fun Shimmer(
    modifier: Modifier,
    shape: Shape = PolkadotTheme.shapes.large
) {
    val shimmerOffset = rememberShimmerOffset(durationMillis = 2000)

    Box(
        modifier = modifier.background(
            brush = shimmerBrush(
                edge = Color(0x1FFFFFFF),
                leftMid = Color(0x05FFFFFF),
                center = Color(0x1FFFFFFF),
                rightMid = Color(0x4DFFFFFF),
                start = Offset(shimmerOffset - 1000f, shimmerOffset - 1000f),
                end = Offset(shimmerOffset, shimmerOffset)
            ),
            shape = shape
        )
    )
}

@Composable
fun rememberShimmerBrush(): Brush {
    val shimmerOffset = rememberShimmerOffset(durationMillis = 1000)
    return shimmerBrush(
        edge = Color(0xFF000000),
        leftMid = Color(0x73000000),
        center = Color(0x4D000000),
        rightMid = Color(0x73000000),
        start = Offset(shimmerOffset, 0f),
        end = Offset(shimmerOffset + 1000f, 0f)
    )
}

/**
 * How far along a surface a shimmer stands, from 0 to 1, starting over each run. Read it while drawing, so a
 * run redraws without recomposing.
 */
@Composable
fun rememberShimmerRun(durationMillis: Int = SHIMMER_HIGHLIGHT_MILLIS): State<Float> =
    rememberInfiniteTransition(label = "shimmer").animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis, easing = LinearEasing),
            repeatMode = RepeatMode.Restart
        ),
        label = "shimmerRun"
    )

/**
 * A band of [color] for a filled surface between [startX] and [endX], such as a progress line: it enters
 * from before the start and leaves past the end as [run] goes from 0 to 1.
 */
fun shimmerHighlightBrush(color: Color, run: Float, startX: Float, endX: Float, bandWidth: Float): Brush {
    val left = startX - bandWidth + (endX - startX + bandWidth) * run
    return shimmerBrush(
        edge = Color.Transparent,
        leftMid = color.copy(alpha = HIGHLIGHT_MID_ALPHA),
        center = color.copy(alpha = HIGHLIGHT_CENTER_ALPHA),
        rightMid = color.copy(alpha = HIGHLIGHT_MID_ALPHA),
        start = Offset(left, 0f),
        end = Offset(left + bandWidth, 0f)
    )
}

@Composable
private fun rememberShimmerOffset(durationMillis: Int): Float =
    SHIMMER_OFFSET_START + SHIMMER_OFFSET_SPAN * rememberShimmerRun(durationMillis).value

private fun shimmerBrush(
    edge: Color,
    leftMid: Color,
    center: Color,
    rightMid: Color,
    start: Offset,
    end: Offset
): Brush = Brush.linearGradient(
    colorStops = arrayOf(
        0.0f to edge,
        0.35f to leftMid,
        0.5f to center,
        0.65f to rightMid,
        1.0f to edge,
    ),
    start = start,
    end = end
)

@Preview(backgroundColor = 0xff000000, showBackground = true)
@Composable
private fun ShimmerPreview() {
    PolkadotTheme {
        Shimmer(modifier = Modifier.width(200.dp).height(46.dp))
    }
}
