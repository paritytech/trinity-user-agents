package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.graphics.Rect
import android.os.Handler
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import android.widget.FrameLayout
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.mockkConstructor
import io.mockk.runs
import io.mockk.slot
import io.mockk.unmockkConstructor
import io.mockk.verify
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.webrtc.EglBase
import org.webrtc.EglRenderer
import org.webrtc.VideoTrack
import uniffi.truapi.MediaFit
import uniffi.truapi.MediaPictureKind
import uniffi.truapi.MediaPictureSource
import uniffi.truapi.MediaPlacement
import uniffi.truapi.MediaRect
import uniffi.truapi.MediaSurface
import uniffi.truapi.MediaViewport

class NativeMediaCompositorTest {
    private val posted = mutableListOf<Runnable>()
    private val attachListener = slot<View.OnAttachStateChangeListener>()
    private val viewports = mutableListOf<MediaViewport?>()
    private val firstHost = FakeHost()
    private val secondHost = FakeHost()
    private val webView = mockk<WebView>(relaxed = true) {
        every { addOnAttachStateChangeListener(capture(attachListener)) } returns Unit
        every { isAttachedToWindow } returns true
        every { parent } returns firstHost.view
        every { scale } returns 1f
        every { width } returns 100
        every { height } returns 100
    }
    private var track: VideoTrack? = null
    private val compositor by lazy { NativeMediaCompositor({ mockk() }, { viewports += it }, { _, _ -> track }) }

    @Before
    fun setUp() {
        mockkConstructor(Handler::class)
        every { anyConstructed<Handler>().post(any()) } answers { posted.add(firstArg()) }
        mockkConstructor(Rect::class)
        every { anyConstructed<Rect>().intersect(any<Int>(), any(), any(), any()) } returns true
        mockkConstructor(EglRenderer::class)
        every { anyConstructed<EglRenderer>().init(any<EglBase.Context>(), any(), any()) } just runs
        every { anyConstructed<EglRenderer>().setMirror(any()) } just runs
        every { anyConstructed<EglRenderer>().clearImage(any(), any(), any(), any()) } just runs
        every { anyConstructed<EglRenderer>().release() } just runs
    }

    @After
    fun tearDown() = unmockkConstructor(Handler::class, Rect::class, EglRenderer::class)

    // A new renderer shows nothing until the next frame, so a rebuilt picture flashes.
    @Test
    fun `a picture that moves keeps its renderer`() {
        val camera = showPicture()

        place(surface(MediaRect(10, 10, 50u, 50u)), layoutRevision = 2uL)
        compositor.refresh()

        verify(exactly = 1) { camera.addSink(any()) }
        verify(exactly = 0) { camera.removeSink(any()) }
    }

    @Test
    fun `a picture is rebuilt when its track or the way it is drawn changes`() {
        val first = showPicture()
        val second = mockk<VideoTrack>(relaxed = true)

        track = second
        compositor.refresh()
        place(surface().copy(mirrored = true), layoutRevision = 2uL)
        place(surface().copy(mirrored = true, fit = MediaFit.CONTAIN), layoutRevision = 3uL)

        verify(exactly = 1) { first.removeSink(any()) }
        verify(exactly = 3) { second.addSink(any()) }
        verify(exactly = 2) { second.removeSink(any()) }
    }

    // The track can be disposed as soon as the picture is gone.
    @Test
    fun `a picture that is no longer shown lets go of its track`() {
        val camera = showPicture()

        track = null
        compositor.refresh()

        verify(exactly = 1) { camera.removeSink(any()) }
    }

    @Test
    fun `a layout pass that changes no size leaves the pictures and the viewport alone`() {
        val camera = showPicture()
        val known = viewports.toList()

        compositor.invalidateViewport()

        assertEquals(known, viewports)
        verify(exactly = 0) { camera.removeSink(any()) }
    }

    @Test
    fun `a new size asks the product for a new layout`() {
        showPicture()
        val known = compositor.current()!!

        every { webView.width } returns 200
        compositor.invalidateViewport()

        assertEquals(known.copy(revision = known.revision + 1uL, width = 200u), viewports.last())
    }

    // ViewGroup crashes when a child is removed while it is still telling its children that they are detached.
    @Test
    fun `detaching takes the viewport at once and leaves the parent alone until it is done`() {
        compositor.attach(webView)

        attachListener.captured.onViewDetachedFromWindow(webView)

        assertEquals(null, viewports.last())
        verify(exactly = 0) { firstHost.view.removeView(any()) }
        runPosted()
        assertEquals(emptyList<View>(), firstHost.layers)
    }

    @Test
    fun `no layer stays in the old parent when the page moves before the removal ran`() {
        compositor.attach(webView)
        attachListener.captured.onViewDetachedFromWindow(webView)

        every { webView.parent } returns secondHost.view
        attachListener.captured.onViewAttachedToWindow(webView)
        runPosted()

        assertEquals(listOf(0, 2), listOf(firstHost.layers.size, secondHost.layers.size))
    }

    private fun showPicture(): VideoTrack {
        compositor.attach(webView)
        val shown = mockk<VideoTrack>(relaxed = true)
        track = shown
        place(surface(), layoutRevision = 1uL)
        return shown
    }

    private fun place(surface: MediaSurface, layoutRevision: ULong) =
        compositor.set("call", compositor.current()!!.revision, layoutRevision, listOf(surface))

    private fun surface(rect: MediaRect = MediaRect(0, 0, 50u, 50u)) = MediaSurface(
        surfaceId = 1u,
        source = MediaPictureSource.Local(MediaPictureKind.CAMERA),
        rect = rect,
        clip = MediaRect(0, 0, 100u, 100u),
        cornerRadius = 0u,
        placement = MediaPlacement.BELOW_PRODUCT,
        depth = 0,
        fit = MediaFit.COVER,
        mirrored = false,
        visible = true,
    )

    private fun runPosted() {
        posted.toList().forEach(Runnable::run)
        posted.clear()
    }

    private class FakeHost {
        val layers = mutableListOf<View>()
        val view = mockk<FrameLayout>(relaxed = true) {
            every { addView(any<View>(), any<Int>(), any<ViewGroup.LayoutParams>()) } answers { layers.add(firstArg()) }
            every { removeView(any<View>()) } answers { layers.remove(firstArg<View>()) }
        }
    }
}
