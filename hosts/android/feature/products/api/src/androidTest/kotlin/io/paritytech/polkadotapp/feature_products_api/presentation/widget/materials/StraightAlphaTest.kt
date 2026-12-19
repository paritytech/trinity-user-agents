package io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials

import android.graphics.Bitmap
import android.graphics.Color
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import java.nio.ByteBuffer

@RunWith(AndroidJUnit4::class)
class StraightAlphaTest {
    // The last layer multiplies its colour by alpha again, so a premultiplied text edge would draw too dark.
    @Test
    fun translucentPixelsReachTheShaderUnmultiplied() {
        val picture = Bitmap.createBitmap(3, 1, Bitmap.Config.ARGB_8888).apply {
            setPixel(0, 0, Color.argb(HALF, OPAQUE, OPAQUE, OPAQUE))
            setPixel(1, 0, Color.RED)
        }

        assertEquals(
            listOf(OPAQUE, OPAQUE, OPAQUE, HALF, OPAQUE, 0, 0, OPAQUE, 0, 0, 0, 0),
            picture.withStraightAlpha().uploadedBytes(),
        )
    }

    private fun Bitmap.uploadedBytes(): List<Int> {
        val bytes = ByteBuffer.allocate(byteCount)
        copyPixelsToBuffer(bytes)
        return bytes.array().map { it.toInt() and OPAQUE }
    }

    private companion object {
        const val OPAQUE = 255
        const val HALF = 128
    }
}
