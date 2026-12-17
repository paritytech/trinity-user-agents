package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.ui.graphics.compositeOver
import io.paritytech.polkadotapp.design.components.docklet.dockletPalette
import io.paritytech.polkadotapp.designsystem.themes.PolkadotAppTheme
import org.junit.Assert.assertTrue
import org.junit.Test

class ContrastTest {
    @Test
    fun `yellow and red text mixed toward the foreground reach the 4 and a half to 1 contrast on the glass`() {
        listOf(PolkadotAppTheme.BerlinDay, PolkadotAppTheme.BerlinNight).forEach { theme ->
            val colors = theme.colors()
            val glass = dockletPalette(colors).glassFill.compositeOver(colors.bg.surface.main)

            listOf(colors.fg.warning, colors.fg.error).forEach { tint ->
                val mixed = IdBarMetrics.mixForContrast(tint, toward = colors.fg.primary, background = glass)
                val ratio = IdBarMetrics.contrastRatio(mixed, glass)

                assertTrue("$theme $tint reaches $ratio", ratio >= IdBarMetrics.MinTextContrast)
            }
        }
    }
}
