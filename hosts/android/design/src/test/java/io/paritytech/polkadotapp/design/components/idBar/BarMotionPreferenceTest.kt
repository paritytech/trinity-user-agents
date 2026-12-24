package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.animation.core.tween
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.dropdown.DropdownMenuMotion
import org.junit.Assert.assertEquals
import org.junit.Test

class BarMotionPreferenceTest {
    @Test
    fun `animations off make the menu a plain fade`() {
        val fadeOnly = DropdownMenuMotion(enter = tween(299), exit = tween(200), startScale = 1f, rise = 0.dp)

        assertEquals(fadeOnly, IdBarMotion.menuMotion(animationsEnabled = false))
    }

    @Test
    fun `animations off remove the press swell`() {
        assertEquals(0.dp, IdBarMotion.pressSwell(animationsEnabled = false))
    }
}
