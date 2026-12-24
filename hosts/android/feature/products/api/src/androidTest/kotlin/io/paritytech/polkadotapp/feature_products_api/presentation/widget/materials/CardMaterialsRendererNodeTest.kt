package io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.mockk.verify
import io.parity.truapi.MaterialsResolution
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.ResolvedMaterials

@RunWith(AndroidJUnit4::class)
class CardMaterialsRendererNodeTest {

    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun aNodeLeavingCompositionReleasesItsSurfaceAndHidesItsStandIn() {
        val surface = mockk<MaterialsSurface>(relaxed = true)
        val onDrawn = slot<() -> Unit>()
        val resolution = mockk<MaterialsResolution> {
            every { resolved } returns MutableStateFlow<ResolvedMaterials?>(null)
        }
        val materials = mockk<CardMaterials>(relaxed = true) {
            every { changes } returns MutableStateFlow(0)
            every { this@mockk.resolution } returns MutableStateFlow(resolution)
            every { allPlain } returns MutableStateFlow(false)
            every { draw(NODE) } returns NodeDraw.Layers(emptyList())
            every { picture(NODE, any()) } returns null
            every { prepared(NODE, any(), any()) } returns MutableStateFlow(null)
            every { surface(NODE, capture(onDrawn)) } returns surface
        }
        val renderer = CardMaterialsRenderer(
            materials,
            mutableStateOf<ImageBitmap?>(null),
            mutableStateOf<LayoutCoordinates?>(null),
        )
        var onScreen by mutableStateOf(true)

        composeRule.setContent {
            if (onScreen) renderer.Node(Modifier.size(100.dp), NODE) {}
        }
        composeRule.runOnIdle { onDrawn.captured() }
        val shownBeforeLeaving = composeRule.runOnIdle { renderer.showsSurface(NODE) }
        composeRule.runOnIdle { onScreen = false }
        composeRule.waitForIdle()

        assertEquals(true to false, shownBeforeLeaving to renderer.showsSurface(NODE))
        verify(exactly = 1) { surface.release() }
    }

    private companion object {
        const val NODE = 0
    }
}
