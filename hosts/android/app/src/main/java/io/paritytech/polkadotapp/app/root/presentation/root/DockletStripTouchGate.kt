package io.paritytech.polkadotapp.app.root.presentation.root

import kotlin.math.hypot
import kotlin.time.Duration

enum class DockletStripAction { Pass, Hold, Replay, Tap, Drop }

class DockletStripTouchGate(private val pullSlop: Float, private val tapTimeout: Duration) {
    private enum class Phase { Idle, Holding, Passing, Dead }

    private var phase = Phase.Idle
    private var downX = 0f
    private var downY = 0f
    private var downTime = Duration.ZERO

    fun onDown(x: Float, y: Float, time: Duration, onStrip: Boolean): DockletStripAction {
        if (!onStrip) {
            phase = Phase.Passing
            return DockletStripAction.Pass
        }
        phase = Phase.Holding
        downX = x
        downY = y
        downTime = time
        return DockletStripAction.Hold
    }

    fun onMove(x: Float, y: Float, time: Duration): DockletStripAction {
        if (phase != Phase.Holding) return current()
        return when {
            time - downTime >= tapTimeout -> die()
            hypot(x - downX, y - downY) > pullSlop -> {
                phase = Phase.Passing
                DockletStripAction.Replay
            }
            else -> DockletStripAction.Hold
        }
    }

    fun onUp(time: Duration): DockletStripAction {
        val action = when {
            phase != Phase.Holding -> current()
            time - downTime < tapTimeout -> DockletStripAction.Tap
            else -> DockletStripAction.Drop
        }
        phase = Phase.Idle
        return action
    }

    fun onCancel(): DockletStripAction {
        val action = if (phase == Phase.Holding) DockletStripAction.Drop else current()
        phase = Phase.Idle
        return action
    }

    fun onSecondPointer(): DockletStripAction = if (phase == Phase.Holding) die() else current()

    fun onOther(): DockletStripAction = current()

    private fun die(): DockletStripAction {
        phase = Phase.Dead
        return DockletStripAction.Drop
    }

    private fun current(): DockletStripAction = when (phase) {
        Phase.Idle, Phase.Passing -> DockletStripAction.Pass
        Phase.Holding -> DockletStripAction.Hold
        Phase.Dead -> DockletStripAction.Drop
    }
}
