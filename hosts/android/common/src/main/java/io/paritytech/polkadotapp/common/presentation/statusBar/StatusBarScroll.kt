package io.paritytech.polkadotapp.common.presentation.statusBar

import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import javax.inject.Inject
import javax.inject.Singleton

@Immutable
data class StatusBarScrollState(
    val contentUnderBar: Boolean,
)

@Singleton
class StatusBarScrollHolder @Inject constructor() {
    private val shownLists = mutableStateListOf<ScrollableState>()

    val state: StatusBarScrollState
        get() = StatusBarScrollState(
            contentUnderBar = shownLists.lastOrNull()?.canScrollBackward == true,
        )

    fun onListShown(list: ScrollableState) {
        shownLists += list
    }

    fun onListGone(list: ScrollableState) {
        shownLists.remove(list)
    }
}

val LocalStatusBarScroll = staticCompositionLocalOf<StatusBarScrollHolder?> { null }

@Composable
fun Modifier.reportsScrollToStatusBar(state: ScrollableState): Modifier {
    val holder = LocalStatusBarScroll.current

    DisposableEffect(holder, state) {
        holder?.onListShown(state)
        onDispose { holder?.onListGone(state) }
    }

    return this
}
