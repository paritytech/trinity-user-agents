package io.paritytech.polkadotapp.feature_chats_impl.presentation.chatSearch.compose.components

import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.rememberScrollableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.nestedScroll
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.SearchPullState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.rememberSearchPullConnection

@Composable
internal fun PullToCloseContainer(
    state: SearchPullState,
    onPullStarted: () -> Unit,
    onPulledClosed: suspend () -> Unit,
    content: @Composable () -> Unit,
) {
    val connection = rememberSearchPullConnection(
        state = state,
        onPulledPast = { onPulledClosed() },
        onPullStarted = onPullStarted,
    )

    Box(
        modifier = Modifier
            .fillMaxSize()
            .nestedScroll(connection)
            // Parts that cannot scroll themselves, like the search bar or an empty state, still forward their drags.
            .scrollable(rememberScrollableState { 0f }, Orientation.Vertical)
            .graphicsLayer {
                translationY = state.offsetPx
                alpha = 1f - state.finishProgress
            }
    ) {
        content()
    }
}
