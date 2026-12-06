package io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.components.product.materials

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.mockk.every
import io.mockk.mockk
import io.mockk.spyk
import io.parity.truapi.MaterialsResolution
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials.MaterialsGl
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials.MaterialsSurface
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.MaterialShader
import uniffi.truapi.NodeMaterials
import uniffi.truapi.ReadyLayer
import uniffi.truapi.ResolvedMaterials

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(AndroidJUnit4::class)
class PocketMaterialsRecoveryTest {
    @get:Rule
    val compose = createComposeRule()

    private val scheduler = TestCoroutineScheduler()
    private val scope = CoroutineScope(SupervisorJob() + StandardTestDispatcher(scheduler))

    @After
    fun tearDown() {
        compose.runOnUiThread { scope.cancel() }
    }

    @Test
    fun aRetryDrawsOnANewSurfaceWhenRecompositionMissesThePlainInterval() {
        val layers = listOf(solidLayer())
        val resolution = mockk<MaterialsResolution>(relaxed = true) {
            every { resolved } returns MutableStateFlow(ResolvedMaterials(listOf(NodeMaterials.Ready(layers)), noiseSeed = 1u))
        }
        val gl = MaterialsGl(InstrumentationRegistry.getInstrumentation().targetContext)
        val card = spyk(CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, scope))
        val surfaces = mutableListOf<MaterialsSurface>()
        every { card.surface(0, any()) } answers {
            (callOriginal() as MaterialsSurface).also { surfaces += it }
        }
        every { card.prepared(0, any(), any()) } returns MutableStateFlow(PreparedLayers(layers, emptyMap(), ByteArray(NOISE_BYTES)))
        val picture = mutableStateOf<ImageBitmap?>(ImageBitmap(SIDE, SIDE))
        val coordinates = mutableStateOf<LayoutCoordinates?>(null)
        val renderer = PocketMaterials(card, picture, coordinates)
        lateinit var lifecycleOwner: CardLifecycle
        compose.runOnUiThread {
            lifecycleOwner = CardLifecycle()
            lifecycleOwner.lifecycle.currentState = Lifecycle.State.RESUMED
        }
        compose.setContent {
            CompositionLocalProvider(LocalLifecycleOwner provides lifecycleOwner) {
                Box(Modifier.size(SIDE.dp).onGloballyPositioned { coordinates.value = it }) {
                    renderer.Node(Modifier.matchParentSize(), node = 0) {}
                }
            }
        }
        compose.waitUntil(TIMEOUT_MILLIS) { renderer.showsSurface(0, generation = 0) }
        compose.mainClock.autoAdvance = false

        compose.runOnUiThread {
            lifecycleOwner.lifecycle.currentState = Lifecycle.State.CREATED
            card.tooSlow(0)
            scheduler.runCurrent()
            scheduler.advanceTimeBy(30_000)
            scheduler.runCurrent()
            assertEquals(1, surfaces.size)
            assertEquals(NodeDraw.Layers(layers), card.draw(0))
            lifecycleOwner.lifecycle.currentState = Lifecycle.State.RESUMED
        }

        compose.mainClock.autoAdvance = true
        compose.waitUntil(TIMEOUT_MILLIS) { renderer.showsSurface(0, generation = 1) }
        compose.runOnIdle {
            assertEquals(2, surfaces.size)
            assertNotSame(surfaces[0], surfaces[1])
        }
    }

    private class CardLifecycle : LifecycleOwner {
        override val lifecycle = LifecycleRegistry(this)
    }

    private fun solidLayer() = ReadyLayer(
        material = ByteArray(32) { 42 },
        shader = MaterialShader(
            vertex = "#version 300 es\nin vec2 position;\nvoid main(){gl_Position=vec4(position,0.,1.);}",
            fragment = "#version 300 es\nprecision highp float;out vec4 result;\nvoid main(){result=vec4(1.,0.,0.,1.);}",
            uniforms = emptyList(),
            vertexBlockSize = 0u,
            fragmentBlockSize = 0u,
            textures = emptyList(),
            readsTime = false,
            readsMotion = false,
        ),
        args = emptyList(),
    )

    private companion object {
        const val SIDE = 32
        const val NOISE_BYTES = 1024 * 1024
        const val TIMEOUT_MILLIS = 10_000L
    }
}
