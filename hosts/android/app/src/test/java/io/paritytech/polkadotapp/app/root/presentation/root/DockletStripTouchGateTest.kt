package io.paritytech.polkadotapp.app.root.presentation.root

import io.paritytech.polkadotapp.design.components.docklet.DockletGestures
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

class DockletStripTouchGateTest {
    private val gate = DockletStripTouchGate(pullSlop = DockletGestures.StripPullSlop.value, tapTimeout = DockletGestures.StripTapTimeout)

    @Test
    fun `a still tap on the strip is held and handed to the screen when the finger lifts`() {
        assertEquals(DockletStripAction.Hold, gate.onDown(X, Y, at(0), onStrip = true))
        assertEquals(DockletStripAction.Hold, gate.onMove(X - 8f, Y, at(100)))

        assertEquals(DockletStripAction.Tap, gate.onUp(at(599)))
    }

    @Test
    fun `moving past 8 dp is a pull that replays the held down, so the glow wakes only then`() {
        gate.onDown(X, Y, at(0), onStrip = true)

        assertEquals(DockletStripAction.Hold, gate.onMove(X - 8f, Y, at(50)))
        assertEquals(DockletStripAction.Replay, gate.onMove(X - 9f, Y, at(80)))
        assertEquals(DockletStripAction.Pass, gate.onMove(X - 100f, Y, at(120)))
        assertEquals(DockletStripAction.Pass, gate.onUp(at(200)))
    }

    @Test
    fun `a still press past 600 ms is neither a tap nor a pull, even if the finger moves later`() {
        gate.onDown(X, Y, at(0), onStrip = true)

        assertEquals(DockletStripAction.Drop, gate.onMove(X - 1f, Y, at(600)))
        assertEquals(DockletStripAction.Drop, gate.onMove(X - 100f, Y, at(700)))
        assertEquals(DockletStripAction.Drop, gate.onUp(at(800)))
    }

    @Test
    fun `a still press lifted at 601 ms with no move in between does nothing`() {
        gate.onDown(X, Y, at(0), onStrip = true)

        assertEquals(DockletStripAction.Drop, gate.onUp(at(601)))
    }

    @Test
    fun `a cancel or a second finger while holding drops the gesture`() {
        gate.onDown(X, Y, at(0), onStrip = true)
        assertEquals(DockletStripAction.Drop, gate.onCancel())

        gate.onDown(X, Y, at(1_000), onStrip = true)
        assertEquals(DockletStripAction.Drop, gate.onSecondPointer())
        assertEquals(DockletStripAction.Drop, gate.onOther())
        assertEquals(DockletStripAction.Drop, gate.onUp(at(1_100)))
    }

    @Test
    fun `a touch off the strip goes straight to the screen`() {
        assertEquals(DockletStripAction.Pass, gate.onDown(X - 30f, Y, at(0), onStrip = false))
        assertEquals(DockletStripAction.Pass, gate.onMove(X - 30f, Y + 2f, at(50)))
        assertEquals(DockletStripAction.Pass, gate.onUp(at(100)))
    }

    @Test
    fun `a new touch after a finished one starts fresh`() {
        gate.onDown(X, Y, at(0), onStrip = true)
        gate.onUp(at(900))

        assertEquals(DockletStripAction.Hold, gate.onDown(X, Y, at(1_000), onStrip = true))
        assertEquals(DockletStripAction.Tap, gate.onUp(at(1_100)))
    }

    private fun at(millis: Long): Duration = millis.milliseconds

    private companion object {
        const val X = 400f
        const val Y = 500f
    }
}
