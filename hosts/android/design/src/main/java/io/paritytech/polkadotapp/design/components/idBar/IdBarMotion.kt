package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.SpringSpec
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.dropdown.DropdownMenuMotion
import kotlin.math.PI
import kotlin.math.min

object IdBarMotion {
    const val BAR_FADE_MILLIS = 324
    const val MENU_OPEN_MILLIS = 299
    const val MENU_CLOSE_MILLIS = 200
    val MENU_CLOSE_EASING = CubicBezierEasing(0.4f, 0f, 1f, 1f)
    const val MENU_START_SCALE = 0.84f
    val MENU_RISE = 6.dp
    const val SIGNAL_STEP_MILLIS = 150
    const val SIGNAL_CYCLE_MILLIS = 1200
    val PRESS_SWELL = 3.dp
    const val PRESS_BRIGHTNESS = 1.2f

    private const val SPRING_RESPONSE_SECONDS = 0.5
    private const val CRITICAL_DAMPING = 1f

    fun spring(): SpringSpec<Float> {
        val angularFrequency = 2 * PI / SPRING_RESPONSE_SECONDS
        return spring(dampingRatio = CRITICAL_DAMPING, stiffness = (angularFrequency * angularFrequency).toFloat())
    }

    fun menuMotion(animationsEnabled: Boolean): DropdownMenuMotion = if (animationsEnabled) {
        DropdownMenuMotion(
            enter = spring(),
            exit = tween(MENU_CLOSE_MILLIS, easing = MENU_CLOSE_EASING),
            startScale = MENU_START_SCALE,
            rise = MENU_RISE,
        )
    } else {
        DropdownMenuMotion(
            enter = tween(MENU_OPEN_MILLIS),
            exit = tween(MENU_CLOSE_MILLIS),
            startScale = 1f,
            rise = 0.dp,
        )
    }

    fun litSignalBars(elapsedMillis: Int, barCount: Int): Int =
        min(barCount, (elapsedMillis % SIGNAL_CYCLE_MILLIS) / SIGNAL_STEP_MILLIS)

    fun pressSwell(animationsEnabled: Boolean): Dp = if (animationsEnabled) PRESS_SWELL else 0.dp
}
