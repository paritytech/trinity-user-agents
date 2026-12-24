package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Test

private val ReferenceScreenWidth = 402.dp

class IdBarGeometryTest {
    @Test
    fun `each product button takes 48 dp from the pill`() {
        val limits = (0..2).map { IdBarMetrics.pillMaxWidth(ReferenceScreenWidth, trailingButtons = it, hasBack = false) }

        assertEquals(listOf(334.dp, 286.dp, 238.dp), limits)
    }

    @Test
    fun `back takes 48 dp from the pill`() {
        val withoutBack = IdBarMetrics.pillMaxWidth(ReferenceScreenWidth, trailingButtons = 1, hasBack = false)
        val withBack = IdBarMetrics.pillMaxWidth(ReferenceScreenWidth, trailingButtons = 1, hasBack = true)

        assertEquals(48.dp, withoutBack - withBack)
    }

    @Test
    fun `a screen too narrow for the controls leaves the pill no width instead of a negative one`() {
        assertEquals(0.dp, IdBarMetrics.pillMaxWidth(100.dp, trailingButtons = 2, hasBack = true))
    }
}
