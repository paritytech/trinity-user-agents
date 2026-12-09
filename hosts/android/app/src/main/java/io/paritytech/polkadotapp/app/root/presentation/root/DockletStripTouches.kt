package io.paritytech.polkadotapp.app.root.presentation.root

import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import kotlin.time.Duration.Companion.milliseconds

class DockletStripTouches(private val gate: DockletStripTouchGate) {
    var catchStrip: Rect? = null
    var overlay: View? = null
    private var heldDown: MotionEvent? = null

    fun dispatch(ev: MotionEvent, content: ViewGroup, dispatchToWindow: (MotionEvent) -> Boolean): Boolean =
        when (action(ev)) {
            DockletStripAction.Pass -> dispatchToWindow(ev)
            DockletStripAction.Hold -> {
                if (ev.actionMasked == MotionEvent.ACTION_DOWN) {
                    takeHeldDown()?.recycle()
                    heldDown = MotionEvent.obtain(ev)
                }
                true
            }
            DockletStripAction.Replay -> {
                takeHeldDown()?.let { down ->
                    dispatchToWindow(down)
                    down.recycle()
                }
                dispatchToWindow(ev)
            }
            DockletStripAction.Tap -> {
                takeHeldDown()?.let { down ->
                    deliverUnderOverlay(content, down, ev)
                    down.recycle()
                }
                true
            }
            DockletStripAction.Drop -> {
                takeHeldDown()?.recycle()
                true
            }
        }

    private fun action(ev: MotionEvent): DockletStripAction {
        val time = ev.eventTime.milliseconds
        return when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> gate.onDown(ev.x, ev.y, time, onStrip = catchStrip?.contains(Offset(ev.x, ev.y)) == true)
            MotionEvent.ACTION_MOVE -> gate.onMove(ev.x, ev.y, time)
            MotionEvent.ACTION_UP -> gate.onUp(time)
            MotionEvent.ACTION_CANCEL -> gate.onCancel()
            MotionEvent.ACTION_POINTER_DOWN -> gate.onSecondPointer()
            else -> gate.onOther()
        }
    }

    private fun takeHeldDown(): MotionEvent? = heldDown.also { heldDown = null }

    private fun deliverUnderOverlay(content: ViewGroup, down: MotionEvent, up: MotionEvent) {
        val location = IntArray(2)
        for (index in content.childCount - 1 downTo 0) {
            val child = content.getChildAt(index)
            if (child === overlay || child.visibility != View.VISIBLE) continue
            child.getLocationInWindow(location)
            val x = down.x - location[0]
            val y = down.y - location[1]
            if (x < 0f || y < 0f || x >= child.width || y >= child.height) continue
            if (child.dispatchShifted(down, location)) {
                child.dispatchShifted(up, location)
                return
            }
        }
    }

    private fun View.dispatchShifted(event: MotionEvent, origin: IntArray): Boolean {
        val shifted = MotionEvent.obtain(event).apply { offsetLocation(-origin[0].toFloat(), -origin[1].toFloat()) }
        return try {
            dispatchTouchEvent(shifted)
        } finally {
            shifted.recycle()
        }
    }
}
