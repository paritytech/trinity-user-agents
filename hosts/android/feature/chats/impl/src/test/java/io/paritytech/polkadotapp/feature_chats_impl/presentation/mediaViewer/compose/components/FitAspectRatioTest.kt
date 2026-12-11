package io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import org.junit.Assert.assertEquals
import org.junit.Test

class FitAspectRatioTest {
    private val viewport = Size(100f, 200f)

    @Test
    fun `fits to the viewport width and centres vertically when media is wider than the viewport`() {
        assertEquals(Rect(left = 0f, top = 75f, right = 100f, bottom = 125f), fitAspectRatio(aspectRatio = 2f, viewport))
    }

    @Test
    fun `fills the viewport when the aspect ratio is unknown`() {
        assertEquals(Rect(Offset.Zero, viewport), fitAspectRatio(aspectRatio = null, viewport))
    }
}
