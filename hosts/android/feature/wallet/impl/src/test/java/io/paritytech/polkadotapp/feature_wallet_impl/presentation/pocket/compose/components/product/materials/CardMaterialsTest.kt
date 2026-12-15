package io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.components.product.materials

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.parity.truapi.MaterialsResolution
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials.CompileGuard
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials.MaterialImageRefused
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials.MaterialsGl
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ImageRef
import uniffi.truapi.ImageSource
import uniffi.truapi.MaterialFailure
import uniffi.truapi.MaterialShader
import uniffi.truapi.NodeMaterials
import uniffi.truapi.Parameter
import uniffi.truapi.ReadyLayer
import uniffi.truapi.ResolvedMaterials

@OptIn(ExperimentalCoroutinesApi::class)
class CardMaterialsTest {
    private val tint = ByteArray(32) { 1 }
    private val layers = listOf(ReadyLayer(tint, shader(), emptyList()))
    private val resolved = MutableStateFlow<ResolvedMaterials?>(null)
    private val resolution = mockk<MaterialsResolution>(relaxed = true) { every { resolved } returns this@CardMaterialsTest.resolved }
    private val guard = mockk<CompileGuard> { every { crashed(any()) } returns false }
    private val allPlain = MutableStateFlow(false)
    private val strainMonitor = mockk<AutoCloseable>(relaxed = true)
    private val gl = mockk<MaterialsGl> {
        every { guard } returns this@CardMaterialsTest.guard
        every { allPlain } returns this@CardMaterialsTest.allPlain
        every { monitorStrain() } returns strainMonitor
    }
    private val materials = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, CoroutineScope(Job()))

    private fun nodes(vararg nodes: NodeMaterials) {
        resolved.value = ResolvedMaterials(nodes.toList(), noiseSeed = 7u)
    }

    @Test
    fun `a node draws its layers once ready, and its children while loading or plain`() {
        val drawn = listOf(
            NodeMaterials.Loading,
            NodeMaterials.Ready(layers),
            NodeMaterials.Plain(MaterialFailure.NOT_FOUND),
        ).map { node ->
            nodes(node)
            materials.draw(0)
        }

        assertEquals(listOf(NodeDraw.Plain, NodeDraw.Layers(layers), NodeDraw.Plain), drawn)
    }

    @Test
    fun `a failed node is reported once and drawn plain, and the other nodes keep drawing`() {
        nodes(NodeMaterials.Ready(layers), NodeMaterials.Ready(layers))

        materials.failed(0, tint, MaterialFailure.UNSUPPORTED)
        materials.failed(0, tint, MaterialFailure.UNSUPPORTED)

        verify(exactly = 1) { resolution.report(0u, tint, MaterialFailure.UNSUPPORTED) }
        assertEquals(NodeDraw.Plain, materials.draw(0))
        assertEquals(NodeDraw.Layers(layers), materials.draw(1))
    }

    // The RFC: stepping down for performance, heat or power saving is not a failure, and is not reported.
    @Test
    fun `a node too slow to draw, or a strained device, goes plain without a report`() {
        nodes(NodeMaterials.Ready(layers), NodeMaterials.Ready(layers))

        materials.tooSlow(0)
        val slowDrawn = listOf(materials.draw(0), materials.draw(1))
        allPlain.value = true

        assertEquals(listOf(NodeDraw.Plain, NodeDraw.Layers(layers)), slowDrawn)
        assertEquals(NodeDraw.Plain, materials.draw(1))
        verify(exactly = 0) { resolution.report(any(), any(), any()) }
    }

    @Test
    fun `a slow node retries after thirty calm seconds without reporting a failure`() = runTest {
        val recovering = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, this)
        nodes(NodeMaterials.Ready(layers))

        recovering.tooSlow(0)
        val dropped = recovering.draw(0)
        advanceTimeBy(29_999)
        val waiting = recovering.draw(0)
        advanceTimeBy(1)
        runCurrent()

        assertEquals(listOf(NodeDraw.Plain, NodeDraw.Plain, NodeDraw.Layers(layers)), listOf(dropped, waiting, recovering.draw(0)))
        assertEquals(2, recovering.changes.value)
        verify(exactly = 1) { strainMonitor.close() }
        verify(exactly = 0) { resolution.report(any(), any(), any()) }
    }

    @Test
    fun `repeated slow callbacks do not postpone a pending retry`() = runTest {
        val recovering = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, this)
        nodes(NodeMaterials.Ready(layers))
        recovering.tooSlow(0)
        advanceTimeBy(15_000)
        recovering.tooSlow(0)
        advanceTimeBy(15_000)
        runCurrent()

        assertEquals(NodeDraw.Layers(layers), recovering.draw(0))
        verify(exactly = 1) { gl.monitorStrain() }
    }

    @Test
    fun `device strain restarts the calm period for a slow node`() = runTest {
        val recovering = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, this)
        nodes(NodeMaterials.Ready(layers))
        recovering.tooSlow(0)
        advanceTimeBy(20_000)
        allPlain.value = true
        runCurrent()
        advanceTimeBy(30_000)
        allPlain.value = false
        runCurrent()
        advanceTimeBy(29_999)
        val waiting = recovering.draw(0)
        advanceTimeBy(1)
        runCurrent()

        assertEquals(listOf(NodeDraw.Plain, NodeDraw.Layers(layers)), listOf(waiting, recovering.draw(0)))
    }

    @Test
    fun `a changed layer list cancels the pending retry`() = runTest {
        val recovering = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, this)
        nodes(NodeMaterials.Ready(layers))
        recovering.tooSlow(0)
        advanceTimeBy(10_000)
        val changed = listOf(ReadyLayer(ByteArray(32) { 2 }, shader(), emptyList()))
        nodes(NodeMaterials.Ready(changed))
        val drawn = recovering.draw(0)
        advanceUntilIdle()

        assertEquals(NodeDraw.Layers(changed), drawn)
        assertEquals(1, recovering.changes.value)
        verify(exactly = 1) { strainMonitor.close() }
    }

    @Test
    fun `a material failure stays plain after a calm period`() = runTest {
        val recovering = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, this)
        nodes(NodeMaterials.Ready(layers))
        recovering.failed(0, tint, MaterialFailure.UNSUPPORTED)
        advanceTimeBy(60_000)

        assertEquals(NodeDraw.Plain, recovering.draw(0))
        verify(exactly = 1) { resolution.report(0u, tint, MaterialFailure.UNSUPPORTED) }
    }

    @Test
    fun `a retry advances only that nodes surface generation without a plain draw`() = runTest {
        val recovering = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, this)
        nodes(NodeMaterials.Ready(layers), NodeMaterials.Ready(layers))
        val firstGeneration = recovering.surfaceGeneration(0)
        recovering.tooSlow(0)
        advanceTimeBy(30_000)
        runCurrent()

        assertEquals(NodeDraw.Layers(layers), recovering.draw(0))
        assertEquals(listOf(0, 1, 0), listOf(firstGeneration, recovering.surfaceGeneration(0), recovering.surfaceGeneration(1)))
    }

    @Test
    fun `a real failure cancels a pending performance retry and reports once`() = runTest {
        val recovering = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, this)
        nodes(NodeMaterials.Ready(layers))
        recovering.tooSlow(0)
        runCurrent()

        recovering.failed(0, tint, MaterialFailure.UNSUPPORTED)
        recovering.failed(0, tint, MaterialFailure.UNSUPPORTED)
        recovering.tooSlow(0)
        advanceTimeBy(60_000)
        runCurrent()

        assertEquals(NodeDraw.Plain, recovering.draw(0))
        verify(exactly = 1) { resolution.report(0u, tint, MaterialFailure.UNSUPPORTED) }
        verify(exactly = 1) { strainMonitor.close() }
    }

    // A material that took the app down while compiling is not compiled again on this device.
    @Test
    fun `a material that crashed a compile draws plain and is reported unsupported once`() {
        every { guard.crashed(tint) } returns true
        nodes(NodeMaterials.Ready(layers))

        val drawn = listOf(materials.draw(0), materials.draw(0))
        repeat(2) { materials.reportCrashed(0) }

        assertEquals(listOf(NodeDraw.Plain, NodeDraw.Plain), drawn)
        verify(exactly = 1) { resolution.report(0u, tint, MaterialFailure.UNSUPPORTED) }
    }

    // Images load in the card's ViewModel scope, once for every copy of the card, and a refused one is told to the product.
    @Test
    fun `a node whose image is refused is reported once and drawn plain`() = runTest {
        val withImage = ReadyLayer(tint, shader(), listOf(Parameter.SamplerFloat(ImageRef.Source(ImageSource.Inline(byteArrayOf(1))))))
        val refusing = CardMaterials(resolution, gl, { Result.failure(MaterialImageRefused(MaterialFailure.UNSUPPORTED)) }, this)
        nodes(NodeMaterials.Ready(listOf(withImage)))
        val draw = NodeDraw.Layers(listOf(withImage))

        val forList = refusing.prepared(0, draw, noiseSeed = 7u)
        val forOpened = refusing.prepared(0, draw, noiseSeed = 7u)
        advanceUntilIdle()

        assertEquals(listOf(null, null, NodeDraw.Plain), listOf(forList.value, forOpened.value, refusing.draw(0)))
        verify(exactly = 1) { resolution.report(0u, tint, MaterialFailure.UNSUPPORTED) }
    }

    private fun shader() = MaterialShader(
        vertex = "",
        fragment = "",
        uniforms = emptyList(),
        vertexBlockSize = 0u,
        fragmentBlockSize = 0u,
        textures = emptyList(),
        readsTime = false,
        readsMotion = false,
    )
}
