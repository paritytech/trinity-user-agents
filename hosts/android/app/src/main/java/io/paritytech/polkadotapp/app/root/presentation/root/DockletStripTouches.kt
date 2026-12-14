package io.paritytech.polkadotapp.app.root.presentation.root

import android.view.MotionEvent
import androidx.compose.ui.geometry.Offset
import kotlin.time.Duration.Companion.milliseconds

class DockletStripTouches(private val gate: DockletStripTouchGate) {
    var catchStrip: DockletCatchStrip? = null
    private var heldDown: MotionEvent? = null

    fun dispatch(ev: MotionEvent, dispatchToWindow: (MotionEvent) -> Boolean): Boolean {
        when (action(ev)) {
            DockletStripAction.Pass -> return dispatchToWindow(ev)
            DockletStripAction.Hold -> if (ev.actionMasked == MotionEvent.ACTION_DOWN) {
                takeHeldDown()?.recycle()
                heldDown = MotionEvent.obtain(ev)
            }
            DockletStripAction.StartPull -> {
                takeHeldDown()?.let { down ->
                    catchStrip?.startPull(down.x, down.y, down.eventTime.milliseconds)
                    down.recycle()
                }
                movePull(ev)
            }
            DockletStripAction.Pull -> movePull(ev)
            DockletStripAction.ReleasePull -> {
                movePull(ev)
                catchStrip?.releasePull()
            }
            DockletStripAction.CancelPull -> catchStrip?.cancelPull()
            DockletStripAction.Tap -> takeHeldDown()?.let { down ->
                dispatchToWindow(down)
                down.recycle()
                dispatchToWindow(ev)
            }
            DockletStripAction.Drop -> takeHeldDown()?.recycle()
        }
        return true
    }

    private fun action(ev: MotionEvent): DockletStripAction {
        val time = ev.eventTime.milliseconds
        return when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> gate.onDown(ev.x, ev.y, time, onStrip = catchStrip?.bounds?.contains(Offset(ev.x, ev.y)) == true)
            MotionEvent.ACTION_MOVE -> gate.onMove(ev.x, ev.y, time)
            MotionEvent.ACTION_UP -> gate.onUp(time)
            MotionEvent.ACTION_CANCEL -> gate.onCancel()
            MotionEvent.ACTION_POINTER_DOWN -> gate.onSecondPointer()
            else -> gate.onOther()
        }
    }

    private fun movePull(ev: MotionEvent) {
        catchStrip?.movePull(ev.x, ev.y, ev.eventTime.milliseconds)
    }

    private fun takeHeldDown(): MotionEvent? = heldDown.also { heldDown = null }
}
