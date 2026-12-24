package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.ui.unit.dp
import org.junit.Assert.assertArrayEquals
import org.junit.Test

private const val ALPHA_TOLERANCE = 0.0001f

class IdBarScrimTest {
    @Test
    fun `the scrim fades from 62 percent to nothing over 102 dp`() {
        val alphas = listOf(0.dp, 51.dp, 102.dp, 150.dp).map(IdBarMetrics::scrimAlphaAt)

        assertArrayEquals(floatArrayOf(0.62f, 0.31f, 0f, 0f), alphas.toFloatArray(), ALPHA_TOLERANCE)
    }
}
