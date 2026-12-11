package io.paritytech.polkadotapp.app.root.presentation.root.compose

import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedCallback
import androidx.activity.OnBackPressedDispatcher
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.Density
import io.paritytech.polkadotapp.design.components.docklet.DockletHideState
import io.paritytech.polkadotapp.design.components.docklet.dockletPoint
import kotlin.time.Duration

class HiddenDockBackCallback(
    private val hideState: DockletHideState,
    private val density: Density,
    private val dispatcher: OnBackPressedDispatcher,
    private val restoresOnBack: Boolean,
    private val uptime: () -> Duration,
) : OnBackPressedCallback(true) {
    private sealed interface StartedBack {
        data object PullsDock : StartedBack

        data class PassesOn(val fromLeftEdge: Boolean, val progressed: Boolean) : StartedBack
    }

    private var started: StartedBack? = null

    override fun handleOnBackStarted(backEvent: BackEventCompat) {
        val point = backEvent.dockletPoint()
        val pullsDock = restoresOnBack && backEvent.swipeEdge == BackEventCompat.EDGE_RIGHT && point.y in hideState.drawbridge.backBand()
        started = if (pullsDock) {
            hideState.startRestore(point, uptime())
            StartedBack.PullsDock
        } else {
            StartedBack.PassesOn(fromLeftEdge = backEvent.swipeEdge == BackEventCompat.EDGE_LEFT, progressed = false)
        }
    }

    override fun handleOnBackProgressed(backEvent: BackEventCompat) {
        when (val back = started) {
            StartedBack.PullsDock -> hideState.moveRestore(backEvent.dockletPoint(), uptime())
            is StartedBack.PassesOn -> started = back.copy(progressed = true)
            null -> Unit
        }
    }

    override fun handleOnBackCancelled() {
        if (started == StartedBack.PullsDock) hideState.cancelDrag()
        started = null
    }

    override fun handleOnBackPressed() {
        val back = started
        started = null
        when (back) {
            StartedBack.PullsDock -> hideState.cancelDrag()
            // A Back key also starts as EDGE_LEFT before API 36; only a swipe reports progress.
            is StartedBack.PassesOn -> passOn(restores = restoresOnBack && !(back.fromLeftEdge && back.progressed))
            null -> passOn(restores = restoresOnBack)
        }
    }

    private fun passOn(restores: Boolean) {
        isEnabled = false
        try {
            if (restores && !dispatcher.hasEnabledCallbacks()) hideState.restore() else dispatcher.onBackPressed()
        } finally {
            isEnabled = true
        }
    }

    private fun BackEventCompat.dockletPoint() = density.dockletPoint(Offset(touchX, touchY))
}
