package io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials

import android.graphics.Bitmap
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.parity.truapi.MaterialsResolution
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.truapi.ImageRef
import uniffi.truapi.ImageSource
import uniffi.truapi.MaterialFailure
import uniffi.truapi.MaterialShader
import uniffi.truapi.NodeMaterials
import uniffi.truapi.Parameter
import uniffi.truapi.ReadyLayer
import uniffi.truapi.ResolvedMaterials

class CardMaterialsTest {
    private val tint = ByteArray(32) { 1 }
    private val layers = listOf(ReadyLayer(tint, shader(), emptyList()))
    private val resolved = MutableStateFlow<ResolvedMaterials?>(null)
    private val resolution = mockk<MaterialsResolution>(relaxed = true) { every { resolved } returns this@CardMaterialsTest.resolved }
    private val guard = mockk<CompileGuard> { every { crashed(any()) } returns false }
    private val allPlain = MutableStateFlow(false)
    private val gl = mockk<MaterialsGl> {
        every { guard } returns this@CardMaterialsTest.guard
        every { allPlain } returns this@CardMaterialsTest.allPlain
    }
    private val materials = CardMaterials(resolution, gl, { Result.failure(UnsupportedOperationException()) }, keepsPixelsWhenHidden = false, CoroutineScope(Job()))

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
        val withImage = withImage()
        val refusing = CardMaterials(resolution, gl, { Result.failure(MaterialImageRefused(MaterialFailure.UNSUPPORTED)) }, keepsPixelsWhenHidden = false, this)
        nodes(NodeMaterials.Ready(listOf(withImage)))
        val draw = NodeDraw.Layers(listOf(withImage))

        val forList = refusing.prepared(0, draw, noiseSeed = 7u)
        val forOpened = refusing.prepared(0, draw, noiseSeed = 7u)
        advanceUntilIdle()

        assertEquals(listOf(null, null, NodeDraw.Plain), listOf(forList.value, forOpened.value, refusing.draw(0)))
        verify(exactly = 1) { resolution.report(0u, tint, MaterialFailure.UNSUPPORTED) }
    }

    // A chat keeps the materials of every card it scrolled past, so one with no copy on screen must hold no pixels.
    @Test
    fun `a card frees its images, noise and pictures once its last copy left, and a dropped node stays dropped`() = runTest {
        var loads = 0
        val card = CardMaterials(resolution, gl, { Result.success(mockk<Bitmap>()).also { loads++ } }, keepsPixelsWhenHidden = false, this)
        val draw = NodeDraw.Layers(listOf(withImage()))
        nodes(NodeMaterials.Ready(draw.layers), NodeMaterials.Ready(draw.layers))

        card.retain()
        card.tooSlow(1)
        val beforeScroll = card.prepared(0, draw, noiseSeed = 7u).filterNotNull().first()
        card.drew(0, draw.layers, mockk())
        card.release()
        card.drew(0, draw.layers, mockk())
        val pictureWhileHidden = card.picture(0, draw)
        card.retain()
        val afterScroll = card.prepared(0, draw, noiseSeed = 7u).filterNotNull().first()

        assertNull(pictureWhileHidden)
        assertEquals(2, loads)
        assertNotSame(beforeScroll.noise, afterScroll.noise)
        assertEquals(listOf(draw, NodeDraw.Plain), listOf(card.draw(0), card.draw(1)))
    }

    @Test
    fun `a card that keeps its pixels loads its images once across a scroll`() = runTest {
        var loads = 0
        val card = CardMaterials(resolution, gl, { Result.success(mockk<Bitmap>()).also { loads++ } }, keepsPixelsWhenHidden = true, this)
        val draw = NodeDraw.Layers(listOf(withImage()))
        nodes(NodeMaterials.Ready(draw.layers))

        card.retain()
        val beforeScroll = card.prepared(0, draw, noiseSeed = 7u).filterNotNull().first()
        card.release()
        card.retain()
        val afterScroll = card.prepared(0, draw, noiseSeed = 7u).filterNotNull().first()

        assertEquals(1 to beforeScroll, loads to afterScroll)
    }

    @Test
    fun `a slot built to keep its pixels loads its images once across a scroll`() = runTest {
        assertEquals(1, loadsAcrossScroll(keepsPixelsWhenHidden = true))
    }

    @Test
    fun `a slot built to free its pixels loads its images again after a scroll`() = runTest {
        assertEquals(2, loadsAcrossScroll(keepsPixelsWhenHidden = false))
    }

    @Test
    fun `a copy that leaves keeps the load another copy waits on, also across a new resolution`() = runTest {
        val image = CompletableDeferred<Result<Bitmap>>()
        val card = CardMaterials(resolution, gl, { image.await() }, keepsPixelsWhenHidden = false, this)
        val draw = NodeDraw.Layers(listOf(withImage()))
        nodes(NodeMaterials.Ready(draw.layers))

        card.retain()
        card.prepared(0, draw, noiseSeed = 7u)
        card.retain()
        val forOpened = card.prepared(0, draw, noiseSeed = 7u)
        runCurrent()
        card.show(mockk(relaxed = true) { every { resolved } returns this@CardMaterialsTest.resolved })
        card.release()
        image.complete(Result.success(mockk()))

        assertEquals(draw.layers, forOpened.filterNotNull().first().layers)
    }

    // Image resolvers on the way to the network turn their cancellation into a failure.
    @Test
    fun `a load cut short by the last release neither drops the node nor reaches the product`() = runTest {
        val draw = NodeDraw.Layers(listOf(withImage()))
        val card = CardMaterials(resolution, gl, { runCatching { awaitCancellation() } }, keepsPixelsWhenHidden = false, this)
        nodes(NodeMaterials.Ready(draw.layers))

        card.retain()
        card.prepared(0, draw, noiseSeed = 7u)
        runCurrent()
        card.release()
        runCurrent()

        assertEquals(draw, card.draw(0))
        verify(exactly = 0) { resolution.report(any(), any(), any()) }
    }

    @Test
    fun `an image loaded after the last release is not kept`() = runTest {
        var loads = 0
        val image = CompletableDeferred<Bitmap>()
        val card = CardMaterials(resolution, gl, { loads++; runCatching { image.await() }.recover { mockk() } }, keepsPixelsWhenHidden = false, this)
        val draw = NodeDraw.Layers(listOf(withImage()))
        nodes(NodeMaterials.Ready(draw.layers))

        card.retain()
        card.prepared(0, draw, noiseSeed = 7u)
        runCurrent()
        card.release()
        runCurrent()
        image.complete(mockk())
        card.retain()
        card.prepared(0, draw, noiseSeed = 7u).filterNotNull().first()

        assertEquals(2, loads)
    }

    private suspend fun TestScope.loadsAcrossScroll(keepsPixelsWhenHidden: Boolean): Int {
        var loads = 0
        val slot = CardMaterialsSlot(gl, { Result.success(mockk<Bitmap>()).also { loads++ } }, this, keepsPixelsWhenHidden = keepsPixelsWhenHidden)
        val card = slot.of(resolution)
        val draw = NodeDraw.Layers(listOf(withImage()))
        nodes(NodeMaterials.Ready(draw.layers))

        card.retain()
        card.prepared(0, draw, noiseSeed = 7u).filterNotNull().first()
        card.release()
        card.retain()
        card.prepared(0, draw, noiseSeed = 7u).filterNotNull().first()

        return loads
    }

    private fun withImage() =
        ReadyLayer(tint, shader(), listOf(Parameter.SamplerFloat(ImageRef.Source(ImageSource.Inline(byteArrayOf(1))))))

    // A new copy of the card shows its node's last picture until its own surface draws, never a look the node has left.
    @Test
    fun `a node's last picture is kept for the next copy only while the node draws the layers it shows`() {
        val picture = mockk<Bitmap>()
        val other = listOf(ReadyLayer(ByteArray(32) { 2 }, shader(), emptyList()))

        materials.retain()
        materials.drew(0, layers, picture)

        assertEquals(listOf(picture, null), listOf(NodeDraw.Layers(layers), NodeDraw.Layers(other)).map { materials.picture(0, it) })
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
