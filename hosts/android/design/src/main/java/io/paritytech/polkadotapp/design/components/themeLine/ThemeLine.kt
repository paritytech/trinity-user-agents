package io.paritytech.polkadotapp.design.components.themeLine

import androidx.compose.ui.graphics.Color
import io.paritytech.polkadotapp.design.theme.AppTheme
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin

/**
 * The line the theme is picked on, in three pieces: the colours from 40° to 200° on the left, white on its own in the
 * middle (black by night: no tint, Berlin), the colours from 200° round to Tokyo's red on the right. The reds between
 * Tokyo and 40° have no designed theme and are left out, so the two ends are not one colour.
 */
internal object ThemeLine {
    private const val START_HUE = 40.0
    private const val OPEN_HUE = 200.0
    private val END_HUE = 360 + AppTheme.Designed.Tokyo.hue
    private const val GRADIENT_STOPS = 32

    /** Half the white piece, as a share of the line. */
    const val MIDDLE = 0.045

    /** Where the white piece starts and ends. */
    const val COLOUR_SHARE = 0.5 - MIDDLE

    /** The hue at a position from 0 to 1, or null on the white piece. */
    fun hue(position: Double): Double? = when {
        position < 0.5 - MIDDLE -> START_HUE + minOf(1.0, position / COLOUR_SHARE) * (OPEN_HUE - START_HUE)
        position > 0.5 + MIDDLE -> {
            val progress = minOf(1.0, (position - 1 + COLOUR_SHARE) / COLOUR_SHARE)
            (OPEN_HUE + progress * (END_HUE - OPEN_HUE)) % 360
        }
        else -> null
    }

    fun position(hue: Double): Double {
        val wrapped = wrapPositive(hue)
        if (wrapped >= START_HUE && wrapped < OPEN_HUE) {
            return (wrapped - START_HUE) / (OPEN_HUE - START_HUE) * COLOUR_SHARE
        }
        val pastOpen = wrapPositive(wrapped - OPEN_HUE)
        if (pastOpen <= END_HUE - OPEN_HUE) {
            return 1 - COLOUR_SHARE + pastOpen / (END_HUE - OPEN_HUE) * COLOUR_SHARE
        }
        val pastEnd = pastOpen - (END_HUE - OPEN_HUE)
        val beforeStart = (START_HUE + 360 - OPEN_HUE) - pastOpen
        return if (pastEnd < beforeStart) 1.0 else 0.0
    }

    /** The colour the line shows at a position. */
    fun color(position: Double, night: Boolean): Color {
        val hue = hue(position) ?: return if (night) Color.Black else Color.White
        return tone(hue, night)
    }

    fun leftGradient(night: Boolean): List<Color> = if (night) nightLeft else dayLeft

    fun rightGradient(night: Boolean): List<Color> = if (night) nightRight else dayRight

    fun wrapPositive(degrees: Double): Double {
        val remainder = degrees % 360
        return if (remainder < 0) remainder + 360 else remainder
    }

    /**
     * The line's own colours: one lightness and chroma for every hue, so the run is even and none goes muddy; a touch
     * lighter by night, so they glow on the dark paper.
     */
    private fun tone(hue: Double, night: Boolean): Color = if (night) {
        Oklch.color(lightness = 0.76, chroma = 0.15, hue = hue)
    } else {
        Oklch.color(lightness = 0.74, chroma = 0.16, hue = hue)
    }

    private val dayLeft by lazy { gradient(START_HUE, OPEN_HUE, night = false) }
    private val dayRight by lazy { gradient(OPEN_HUE, END_HUE, night = false) }
    private val nightLeft by lazy { gradient(START_HUE, OPEN_HUE, night = true) }
    private val nightRight by lazy { gradient(OPEN_HUE, END_HUE, night = true) }

    private fun gradient(start: Double, end: Double, night: Boolean): List<Color> = (0..GRADIENT_STOPS).map { index ->
        tone((start + (end - start) * index / GRADIENT_STOPS) % 360, night)
    }
}

/** OKLCH to sRGB. A colour outside sRGB keeps its lightness and hue and gives up chroma until it fits. */
private object Oklch {
    private const val GAMUT_STEPS = 14
    private const val GAMUT_TOLERANCE = 1e-4

    fun color(lightness: Double, chroma: Double, hue: Double): Color {
        var rgb = linear(lightness, chroma, hue)
        if (!inGamut(rgb)) {
            var low = 0.0
            var high = chroma
            repeat(GAMUT_STEPS) {
                val mid = (low + high) / 2
                if (inGamut(linear(lightness, mid, hue))) low = mid else high = mid
            }
            rgb = linear(lightness, low, hue)
        }
        val channels = rgb.map { value -> (gamma(maxOf(0.0, value)).coerceIn(0.0, 1.0) * 255).roundToInt() }
        return Color(red = channels[0], green = channels[1], blue = channels[2])
    }

    private fun linear(lightness: Double, chroma: Double, hue: Double): List<Double> {
        val radians = hue * PI / 180
        val a = chroma * cos(radians)
        val b = chroma * sin(radians)
        val long = (lightness + 0.3963377774 * a + 0.2158037573 * b).pow(3)
        val medium = (lightness - 0.1055613458 * a - 0.0638541728 * b).pow(3)
        val short = (lightness - 0.0894841775 * a - 1.2914855480 * b).pow(3)
        return listOf(
            4.0767416621 * long - 3.3077115913 * medium + 0.2309699292 * short,
            -1.2684380046 * long + 2.6097574011 * medium - 0.3413193965 * short,
            -0.0041960863 * long - 0.7034186147 * medium + 1.7076147010 * short
        )
    }

    private fun inGamut(rgb: List<Double>) = rgb.all { it >= -GAMUT_TOLERANCE && it <= 1 + GAMUT_TOLERANCE }

    private fun gamma(value: Double) = if (value <= 0.0031308) 12.92 * value else 1.055 * value.pow(1 / 2.4) - 0.055
}
