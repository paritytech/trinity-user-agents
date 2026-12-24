package io.paritytech.polkadotapp.app.root.presentation.root

import kotlin.math.abs
import kotlin.math.hypot

// A press counts only once it lifts or scrolls: the tap that turns auto-hide off must not start a hide, and a Back swipe's down reaches the app before the system cancels the stream.
class DockletAutoHideTouchGate(private val touchSlop: Float) {
    private var held: DockletInput.Touch? = null
    private var heldOnBackGestureEdge = false

    fun onDown(touch: DockletInput.Touch, onBackGestureEdge: Boolean) {
        held = touch
        heldOnBackGestureEdge = onBackGestureEdge
    }

    fun onMove(x: Float, y: Float): DockletInput.Touch? {
        val down = held ?: return null
        val dx = abs(x - down.x)
        val dy = abs(y - down.y)
        val scrolled = if (heldOnBackGestureEdge) dy > touchSlop && dy > dx else hypot(dx, dy) > touchSlop
        if (!scrolled) return null
        held = null
        return down
    }

    fun onUp(): DockletInput.Touch? = held.also { held = null }

    fun onCancel() {
        held = null
    }
}
