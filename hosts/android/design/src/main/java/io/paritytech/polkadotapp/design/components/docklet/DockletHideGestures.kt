package io.paritytech.polkadotapp.design.components.docklet

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.DpOffset
import kotlin.time.Duration.Companion.milliseconds

@Composable
fun rememberDockletHideSwipe(state: DockletHideState, enabled: () -> Boolean): Modifier {
    val placement = remember { DockletPlacement() }
    val currentEnabled by rememberUpdatedState(enabled)
    return Modifier
        .onGloballyPositioned { placement.coordinates = it }
        .pointerInput(state) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                if (!currentEnabled()) return@awaitEachGesture

                val downRoot = placement.rootOf(down.position)
                var direction = DockletDirection.Undecided
                var hiding = false
                fun classify(position: Offset) {
                    if (direction != DockletDirection.Undecided || hiding) return
                    val delta = placement.rootOf(position) - downRoot
                    direction = DockletGestures.direction(DpOffset(delta.x.toDp(), delta.y.toDp()), settling = false)
                    if (direction == DockletDirection.Sideways) {
                        hiding = true
                        state.startHide(dockletPoint(downRoot), down.uptimeMillis.milliseconds)
                    }
                }
                if (state.isMoving) {
                    hiding = true
                    down.consume()
                    state.startHide(dockletPoint(downRoot), down.uptimeMillis.milliseconds)
                }
                var released = false
                try {
                    while (true) {
                        val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                        if (!change.pressed) {
                            released = !change.isConsumed
                            classify(change.position)
                            if (hiding) state.moveHide(dockletPoint(placement.rootOf(change.position)), change.uptimeMillis.milliseconds)
                            if (hiding || direction == DockletDirection.Vertical) change.consume()
                            break
                        }
                        val changeRoot = placement.rootOf(change.position)
                        classify(change.position)
                        if (hiding) state.moveHide(dockletPoint(changeRoot), change.uptimeMillis.milliseconds)
                        if (hiding || direction == DockletDirection.Vertical) change.consume()
                    }
                } finally {
                    if (hiding && !released) state.cancelDrag()
                }
                if (hiding && released) state.releaseHide()
            }
        }
}

fun Density.dockletPoint(root: Offset) = DockletPoint(root.x.toDp().value, root.y.toDp().value)

internal class DockletPlacement {
    var coordinates: LayoutCoordinates? = null

    fun rootOf(local: Offset): Offset = coordinates?.takeIf { it.isAttached }?.localToRoot(local) ?: local
}
