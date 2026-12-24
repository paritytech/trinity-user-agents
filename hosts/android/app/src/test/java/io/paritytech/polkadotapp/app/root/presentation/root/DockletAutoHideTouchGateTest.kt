package io.paritytech.polkadotapp.app.root.presentation.root

import org.junit.Assert.assertEquals
import org.junit.Test

class DockletAutoHideTouchGateTest {
    private val gate = DockletAutoHideTouchGate(touchSlop = Slop)

    @Test
    fun `a tap counts when the finger lifts, not when it lands`() {
        gate.onDown(Inside, onBackGestureEdge = false)
        assertEquals(null, gate.onMove(Inside.x + Slop, Inside.y))

        assertEquals(Inside, gate.onUp())
        assertEquals(null, gate.onUp())
    }

    @Test
    fun `a scroll away from the Back edges counts once it moves past the slop in any direction`() {
        gate.onDown(Inside, onBackGestureEdge = false)

        assertEquals(Inside, gate.onMove(Inside.x + Slop + 1f, Inside.y))
        assertEquals(null, gate.onUp())
    }

    @Test
    fun `a Back swipe the system takes never counts`() {
        gate.onDown(Edge, onBackGestureEdge = true)
        assertEquals(null, gate.onMove(Edge.x + 40f, Edge.y + Slop + 4f))
        gate.onCancel()

        assertEquals(null, gate.onUp())
    }

    @Test
    fun `a scroll from a Back edge counts once it moves steeply past the slop`() {
        gate.onDown(Edge, onBackGestureEdge = true)

        assertEquals(null, gate.onMove(Edge.x + 2f, Edge.y + Slop))
        assertEquals(Edge, gate.onMove(Edge.x + 2f, Edge.y + Slop + 1f))
        assertEquals(null, gate.onUp())
    }

    private companion object {
        const val Slop = 8f
        val Inside = DockletInput.Touch(540f, 1200f)
        val Edge = DockletInput.Touch(4f, 1200f)
    }
}
