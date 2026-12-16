package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.os.Handler
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import android.widget.FrameLayout
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkConstructor
import io.mockk.slot
import io.mockk.unmockkConstructor
import io.mockk.verify
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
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
    private val compositor by lazy { NativeMediaCompositor({ mockk() }, { viewports += it }, { _, _ -> null }) }

    @Before
    fun setUp() {
        mockkConstructor(Handler::class)
        every { anyConstructed<Handler>().post(any()) } answers { posted.add(firstArg()) }
    }

    @After
    fun tearDown() = unmockkConstructor(Handler::class)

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
