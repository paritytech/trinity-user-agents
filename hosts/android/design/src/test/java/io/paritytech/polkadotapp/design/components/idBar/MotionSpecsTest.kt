package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.dropdown.DropdownMenuMotion
import org.junit.Assert.assertEquals
import org.junit.Test

private const val SPRING_TOLERANCE = 0.01f

class MotionSpecsTest {
    @Test
    fun `the menu opens on the spring from 84 percent and six dp low and closes in 200 ms`() {
        val expected = DropdownMenuMotion(
            enter = IdBarMotion.spring(),
            exit = tween(200, easing = CubicBezierEasing(0.4f, 0f, 1f, 1f)),
            startScale = 0.84f,
            rise = 6.dp,
        )

        assertEquals(expected, IdBarMotion.menuMotion(animationsEnabled = true))
    }

    @Test
    fun `connecting lights one more bar every 150 ms and restarts each 1200 ms`() {
        val lit = listOf(0, 149, 150, 300, 450, 600, 1199, 1200, 1350).map { IdBarMotion.litSignalBars(it, barCount = 4) }

        assertEquals(listOf(0, 0, 1, 2, 3, 4, 4, 0, 1), lit)
    }

    @Test
    fun `the spring is critically damped with a half second response`() {
        val spring = IdBarMotion.spring()
        val responseSeconds = 2 * Math.PI / Math.sqrt(spring.stiffness.toDouble())

        assertEquals(1f, spring.dampingRatio)
        assertEquals(0.5f, responseSeconds.toFloat(), SPRING_TOLERANCE)
    }
}
