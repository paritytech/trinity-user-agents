package io.paritytech.polkadotapp.feature_chats_impl.presentation.list.compose.components

import androidx.compose.animation.core.Spring
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.layout
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.SearchPullState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.rememberSearchPullConnection
import kotlin.math.roundToInt

/**
 * Hosts a [header] that stays hidden above [content] until the user drags downwards.
 *
 * The reveal is driven by nested scroll rather than by making the header the first list item:
 * a list shorter than the viewport has no scroll range of its own, but still forwards the whole
 * drag to [NestedScrollConnection.onPostScroll], so the gesture works with a short or empty list too.
 */
@Composable
internal fun SearchRevealContainer(
    state: SearchPullState,
    onPulledOpen: () -> Unit,
    header: @Composable () -> Unit,
    content: @Composable () -> Unit,
) {
    val connection = rememberSearchPullConnection(
        state = state,
        onPulledPast = { releaseVelocity ->
            val isOpened = state.finish(
                targetPx = state.fullPx,
                releaseVelocity = releaseVelocity,
                dampingRatio = Spring.DampingRatioLowBouncy,
            )
            if (isOpened) onPulledOpen()
        },
    )

    // A list kept rather than recreated comes back with the header hidden. Not on stop: a fragment stops as soon as
    // search is navigated to, and the list must stay faded out while search fades in over it.
    LifecycleEventEffect(Lifecycle.Event.ON_START) { state.reset() }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .clipToBounds()
            .nestedScroll(connection)
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .statusBarsPadding()
                .clipToBounds()
                .layout { measurable, constraints ->
                    val placeable = measurable.measure(constraints)
                    // Placement uses the measured height directly so the header never flashes
                    // at the top before its size is known.
                    state.fullPx = placeable.height.toFloat()

                    layout(placeable.width, placeable.height) {
                        placeable.place(0, (state.offsetPx - placeable.height).roundToInt())
                    }
                }
        ) {
            header()
        }

        Box(
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer {
                    translationY = state.offsetPx
                    alpha = 1f - state.finishProgress
                }
        ) {
            content()
        }
    }
}
