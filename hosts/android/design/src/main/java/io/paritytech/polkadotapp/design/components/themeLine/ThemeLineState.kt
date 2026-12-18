package io.paritytech.polkadotapp.design.components.themeLine

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import io.paritytech.polkadotapp.design.theme.AppTheme
import kotlin.math.abs
import kotlin.math.roundToInt

private const val SNAP_DEGREES = 10.0

/**
 * A theme picked as a place on the theme line: a hue by day or by night, or no tint in the middle (Berlin). A light
 * hue that lands close to a designed theme takes that theme.
 */
@Stable
class ThemeLineState internal constructor(
    initialTheme: AppTheme,
    private val onSettle: (AppTheme) -> Unit
) {
    /** Follows the knob while it is dragged. */
    var theme by mutableStateOf(initialTheme)
        private set

    /** Changes only once the knob comes to rest. */
    var settledTheme by mutableStateOf(initialTheme)
        private set

    var position by mutableDoubleStateOf(placeOf(initialTheme).first)
        private set

    var night by mutableStateOf(placeOf(initialTheme).second)
        private set

    var isDragging by mutableStateOf(false)
        private set

    /** On the white piece: no tint (Berlin). */
    val isNeutral: Boolean get() = ThemeLine.hue(position) == null

    internal val knobColor: Color get() = ThemeLine.color(position, night)

    /** Counts the designed themes the knob has come onto, for a tick each time. */
    internal var anchorArrivals by mutableIntStateOf(0)
        private set

    private var lastAnchor: AppTheme.Designed? = null

    internal fun drag(to: Double) {
        isDragging = true
        move(to, settle = false)
    }

    internal fun endDrag() {
        isDragging = false
        move(position, settle = true)
    }

    fun selectNight(night: Boolean) {
        if (night == this.night) return
        this.night = night
        move(position, settle = true)
    }

    private fun move(newPosition: Double, settle: Boolean) {
        var target = newPosition.coerceIn(0.0, 1.0)
        val hue = ThemeLine.hue(target)
        val nearAnchor = if (hue == null || night) null else AppTheme.Designed.entries.firstOrNull { anchor ->
            abs(ThemeLine.wrapPositive(hue - anchor.hue + 180) - 180) < SNAP_DEGREES
        }

        val next = when {
            hue == null -> {
                if (settle) target = 0.5
                AppTheme.Berlin(night)
            }
            settle && nearAnchor != null -> {
                target = ThemeLine.position(nearAnchor.hue)
                nearAnchor
            }
            else -> AppTheme.Hue.wrapping(hue.roundToInt(), night)
        }

        if (nearAnchor != null && nearAnchor != lastAnchor) anchorArrivals++
        lastAnchor = nearAnchor
        position = target
        theme = next

        if (settle && next != settledTheme) {
            settledTheme = next
            onSettle(next)
        }
    }

    private companion object {
        fun placeOf(theme: AppTheme): Pair<Double, Boolean> = when (theme) {
            is AppTheme.Berlin -> 0.5 to theme.night
            is AppTheme.Designed -> ThemeLine.position(theme.hue) to false
            is AppTheme.Hue -> ThemeLine.position(theme.degrees.toDouble()) to theme.night
        }
    }
}

@Composable
fun rememberThemeLineState(initialTheme: AppTheme, onSettle: (AppTheme) -> Unit): ThemeLineState {
    val currentOnSettle by rememberUpdatedState(onSettle)
    return remember { ThemeLineState(initialTheme) { currentOnSettle(it) } }
}
