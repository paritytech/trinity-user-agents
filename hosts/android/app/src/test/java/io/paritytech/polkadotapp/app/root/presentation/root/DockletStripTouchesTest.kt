package io.paritytech.polkadotapp.app.root.presentation.root

import android.view.MotionEvent
import androidx.compose.ui.geometry.Rect
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkStatic
import io.mockk.unmockkStatic
import io.mockk.verifyOrder
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import kotlin.time.Duration.Companion.milliseconds

class DockletStripTouchesTest {
    private val catchStrip: DockletCatchStrip = mockk(relaxed = true) {
        every { bounds } returns Rect(left = 1070f, top = 1000f, right = 1080f, bottom = 1600f)
    }
    private val touches = DockletStripTouches(DockletStripTouchGate(pullSlop = 8f, tapTimeout = 600.milliseconds)).apply {
        catchStrip = this@DockletStripTouchesTest.catchStrip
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
    fun `a pull from the strip drives the Docklet from where the finger landed and never reaches the screen`() {
        touches.dispatch(event(MotionEvent.ACTION_DOWN, x = 1075f, time = 0), dispatchToWindow)
        touches.dispatch(event(MotionEvent.ACTION_MOVE, x = 1060f, time = 50), dispatchToWindow)
        touches.dispatch(event(MotionEvent.ACTION_UP, x = 900f, time = 120), dispatchToWindow)

        verifyOrder {
            catchStrip.startPull(1075f, Y, 0.milliseconds)
            catchStrip.movePull(1060f, Y, 50.milliseconds)
            catchStrip.movePull(900f, Y, 120.milliseconds)
            catchStrip.releasePull()
        }
        assertEquals(emptyList<Int>(), windowEvents)
    }

    @Test
    fun `a tap on the strip reaches the screen as a down and an up`() {
        touches.dispatch(event(MotionEvent.ACTION_DOWN, x = 1075f, time = 0), dispatchToWindow)
        touches.dispatch(event(MotionEvent.ACTION_UP, x = 1075f, time = 100), dispatchToWindow)

        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), windowEvents)
    }

    private fun event(action: Int, x: Float, time: Long): MotionEvent = mockk(relaxed = true) {
        every { actionMasked } returns action
        every { this@mockk.x } returns x
        every { y } returns Y
        every { eventTime } returns time
    }

    private fun copyOf(source: MotionEvent): MotionEvent = event(source.actionMasked, source.x, source.eventTime)

    private companion object {
        const val Y = 1300f
    }
}
