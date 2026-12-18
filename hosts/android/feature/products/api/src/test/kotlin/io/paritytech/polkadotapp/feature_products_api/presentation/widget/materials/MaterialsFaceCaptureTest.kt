package io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials

import android.graphics.Bitmap
import androidx.compose.ui.unit.IntSize
import io.mockk.every
import io.mockk.mockk
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

class MaterialsFaceCaptureTest {
    // Each capture is held several times over as ARGB, so a product must not choose how much memory that takes.
    @Test
    fun `a face with more pixels than the largest material image is not captured`() {
        val pocketCard = IntSize(1080, 680)
        val largest = IntSize(2048, 2048)
        val overByOneRow = IntSize(2048, 2049)
        val endlessChatCard = IntSize(1080, 16_000)

        assertEquals(
            listOf(false, false, true, true),
            listOf(pocketCard, largest, overByOneRow, endlessChatCard).map { it.tooLargeToCapture },
        )
    }

    // A Pocket card pictures itself over an opaque background several times a second, and must not pay for a copy.
    @Test
    fun `an opaque picture is drawn as it was captured`() {
        val opaque = mockk<Bitmap> {
            every { width } returns 2
            every { height } returns 2
            every { getPixels(any(), any(), any(), any(), any(), any(), any()) } answers { firstArg<IntArray>().fill(OPAQUE_GREY) }
        }

        assertSame(opaque, opaque.withStraightAlpha())
    }

    private companion object {
        const val OPAQUE_GREY = 0xFF808080.toInt()
    }
}
