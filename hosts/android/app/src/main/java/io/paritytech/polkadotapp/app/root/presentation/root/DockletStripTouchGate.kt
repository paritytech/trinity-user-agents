package io.paritytech.polkadotapp.app.root.presentation.root

import kotlin.math.hypot
import kotlin.time.Duration

enum class DockletStripAction { Pass, Hold, StartPull, Pull, ReleasePull, CancelPull, Tap, Drop }

class DockletStripTouchGate(private val pullSlop: Float, private val tapTimeout: Duration) {
    private enum class Phase { Idle, Holding, Passing, Pulling, Ignoring }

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
            time - downTime >= tapTimeout -> ignoreUntilUp()
            hypot(x - downX, y - downY) > pullSlop -> {
                phase = Phase.Pulling
                DockletStripAction.StartPull
            }
            else -> DockletStripAction.Hold
        }
    }

    fun onUp(time: Duration): DockletStripAction {
        val action = when (phase) {
            Phase.Holding -> if (time - downTime < tapTimeout) DockletStripAction.Tap else DockletStripAction.Drop
            Phase.Pulling -> DockletStripAction.ReleasePull
            else -> current()
        }
        phase = Phase.Idle
        return action
    }

    fun onCancel(): DockletStripAction {
        val action = when (phase) {
            Phase.Holding -> DockletStripAction.Drop
            Phase.Pulling -> DockletStripAction.CancelPull
            else -> current()
        }
        phase = Phase.Idle
        return action
    }

    fun onSecondPointer(): DockletStripAction = if (phase == Phase.Holding) ignoreUntilUp() else current()

    fun onOther(): DockletStripAction = current()

    private fun ignoreUntilUp(): DockletStripAction {
        phase = Phase.Ignoring
        return DockletStripAction.Drop
    }

    private fun current(): DockletStripAction = when (phase) {
        Phase.Idle, Phase.Passing -> DockletStripAction.Pass
        Phase.Holding -> DockletStripAction.Hold
        Phase.Pulling -> DockletStripAction.Pull
        Phase.Ignoring -> DockletStripAction.Drop
    }
}
