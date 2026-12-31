package io.paritytech.polkadotapp.design.components.avatar.cottoncandy

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.toOffset
import kotlin.math.roundToInt

/** The Cotton Candy avatar as a [Painter], so it can also stand in for an image that is loading or failed to load. */
@Composable
fun rememberCottonCandyPainter(spec: CottonCandySpec, letter: String, style: TextStyle): Painter {
    val textMeasurer = rememberTextMeasurer()

    return remember(spec, letter, style, textMeasurer) {
        CottonCandyPainter(spec, letter, { style }, textMeasurer)
    }
}

/**
 * Draws [spec] into a circle that fills the smaller side, with [letter] centred over it in the font [textStyle] gives
 * for the avatar's diameter.
 * Colour, weight and shadow of the letter come from the spec. Uses gradients only, so it looks the same from API 29.
 */
class CottonCandyPainter(
    private val spec: CottonCandySpec,
    private val letter: String,
    private val textStyle: (Dp) -> TextStyle,
    private val textMeasurer: TextMeasurer,
) : Painter() {
    override val intrinsicSize: Size = Size.Unspecified

    private val disc = Path().apply { addOval(Rect(0f, 0f, 1024f, 1024f)) }

    override fun DrawScope.onDraw() {
        val side = size.minDimension
        val k = side / 1024f
        withTransform({
            translate((size.width - side) / 2, (size.height - side) / 2)
            scale(k, k, pivot = Offset.Zero)
            clipPath(disc)
        }) {
            drawDisc()
        }
        if (letter.isNotEmpty()) drawLetter(side)
    }

    private fun DrawScope.drawDisc() {
        val (ax1, ay1, ax2, ay2) = spec.axis.map { it.toFloat() }
        drawRect(
            brush = Brush.linearGradient(
                CottonCandyRecipe.base.first to Color(spec.pale1),
                CottonCandyRecipe.base.second to Color(spec.pale2),
                start = Offset(ax1, ay1),
                end = Offset(ax2, ay2),
            ),
            size = Size(1024f, 1024f),
        )
        spec.clouds.zip(listOf(spec.one, spec.two)).forEach { (cloud, argb) ->
            val reach = cloud.rx * CottonCandyRecipe.CLOUD_REACH
            withTransform({
                translate(cloud.x.toFloat(), cloud.y.toFloat())
                rotate(cloud.rotation.toFloat(), pivot = Offset.Zero)
                scale(1f, cloud.ry.toFloat() / cloud.rx, pivot = Offset.Zero)
            }) {
                drawCircle(
                    brush = Brush.radialGradient(*stops(Color(argb), CottonCandyRecipe.cloud), center = Offset.Zero, radius = reach),
                    radius = reach,
                    center = Offset.Zero,
                )
            }
        }
        val middle = Offset(512f, 512f)
        drawCircle(
            brush = Brush.radialGradient(*stops(Color(spec.edge), CottonCandyRecipe.edge), center = middle, radius = 512f),
            radius = 512f,
            center = middle,
        )
    }

    private fun DrawScope.drawLetter(side: Float) {
        // Android takes a blur radius, which Skia turns into sigma = 0.57735 * radius + 0.5.
        val sigma = CottonCandyRecipe.LETTER_SHADOW_SIGMA * side / 1024f
        val shadow = Shadow(
            color = Color(spec.inkShadow).copy(alpha = CottonCandyRecipe.LETTER_SHADOW_OPACITY),
            offset = Offset.Zero,
            blurRadius = ((sigma - 0.5f) / 0.57735f).coerceAtLeast(0.01f),
        )
        val letterStyle = textStyle(side.toDp()).copy(color = Color(spec.ink), fontWeight = FontWeight.Light, textAlign = TextAlign.Center, shadow = shadow)
        val layout = textMeasurer.measure(letter, letterStyle)
        val topLeft = Alignment.Center.align(layout.size, IntSize(size.width.roundToInt(), size.height.roundToInt()), layoutDirection)
        drawText(textLayoutResult = layout, topLeft = topLeft.toOffset())
    }

    private fun stops(colour: Color, list: List<Pair<Float, Float>>): Array<Pair<Float, Color>> =
        list.map { (offset, alpha) -> offset to colour.copy(alpha = alpha) }.toTypedArray()
}
