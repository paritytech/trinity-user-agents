package io.paritytech.polkadotapp.app.root.presentation.root

import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import androidx.compose.ui.geometry.Rect
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkStatic
import io.mockk.slot
import io.mockk.unmockkStatic
import io.mockk.verify
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import kotlin.time.Duration.Companion.milliseconds

class DockletStripTouchesTest {
    private val touches = DockletStripTouches(DockletStripTouchGate(pullSlop = 8f, tapTimeout = 600.milliseconds)).apply {
        catchStrip = Rect(left = 1070f, top = 1000f, right = 1080f, bottom = 1600f)
    }
    private val windowEvents = mutableListOf<Int>()
    private val dispatchToWindow: (MotionEvent) -> Boolean = { windowEvents += it.actionMasked; true }

    @Before
    fun setUp() {
        mockkStatic(MotionEvent::class)
        every { MotionEvent.obtain(any<MotionEvent>()) } answers { copyOf(firstArg()) }
    }

    @After
    fun tearDown() {
        unmockkStatic(MotionEvent::class)
    }

    @Test
    fun `a pull from the strip hands the held down to the window before the move`() {
        touches.dispatch(event(MotionEvent.ACTION_DOWN, x = 1075f, time = 0), content(), dispatchToWindow)
        touches.dispatch(event(MotionEvent.ACTION_MOVE, x = 1060f, time = 50), content(), dispatchToWindow)

        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE), windowEvents)
    }

    @Test
    fun `a tap on the strip skips the overlay and reaches the view under it at its own coordinates`() {
        val underneath = child(originX = 6, originY = 200)
        val overlay = child(originX = 0, originY = 0)
        touches.overlay = overlay

        touches.dispatch(event(MotionEvent.ACTION_DOWN, x = 1075f, time = 0), content(underneath, overlay), dispatchToWindow)
        touches.dispatch(event(MotionEvent.ACTION_UP, x = 1075f, time = 100), content(underneath, overlay), dispatchToWindow)

        val received = mutableListOf<MotionEvent>()
        verify(exactly = 2) { underneath.dispatchTouchEvent(capture(received)) }
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), received.map { it.actionMasked })
        received.forEach { verify { it.offsetLocation(-6f, -200f) } }
        verify(exactly = 0) { overlay.dispatchTouchEvent(any()) }
        assertEquals(emptyList<Int>(), windowEvents)
    }

    private fun event(action: Int, x: Float, time: Long): MotionEvent = mockk(relaxed = true) {
        every { actionMasked } returns action
        every { this@mockk.x } returns x
        every { y } returns 1300f
        every { eventTime } returns time
    }

    private fun copyOf(source: MotionEvent): MotionEvent = event(source.actionMasked, source.x, source.eventTime)

    private fun content(vararg children: View): ViewGroup = mockk {
        every { childCount } returns children.size
        every { getChildAt(any()) } answers { children[firstArg()] }
    }

    private fun child(originX: Int, originY: Int): View = mockk(relaxed = true) {
        val location = slot<IntArray>()
        every { getLocationInWindow(capture(location)) } answers {
            location.captured[0] = originX
            location.captured[1] = originY
        }
        every { visibility } returns View.VISIBLE
        every { width } returns 1080
        every { height } returns 2340
        every { dispatchTouchEvent(any()) } returns true
    }
}
