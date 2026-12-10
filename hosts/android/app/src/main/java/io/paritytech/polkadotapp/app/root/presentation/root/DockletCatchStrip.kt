package io.paritytech.polkadotapp.app.root.presentation.root

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.unit.Density
import io.paritytech.polkadotapp.design.components.docklet.DockletHideState
import io.paritytech.polkadotapp.design.components.docklet.dockletPoint
import kotlin.time.Duration

class DockletCatchStrip(val bounds: Rect, private val state: DockletHideState, private val density: Density) {
    fun startPull(x: Float, y: Float, time: Duration) = state.startRestore(density.dockletPoint(Offset(x, y)), time)

    fun movePull(x: Float, y: Float, time: Duration) = state.moveRestore(density.dockletPoint(Offset(x, y)), time)

    fun releasePull() = state.releaseRestore()

    fun cancelPull() = state.cancelDrag()
}
