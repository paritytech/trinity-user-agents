package io.paritytech.polkadotapp.feature_chats_impl.presentation.util

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.Velocity
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

// Share of the search bar's height to pull: a little past it, so a casual pull doesn't open or close search.
private const val PullThreshold = 1.1f

/**
 * A pull that opens search from the chat list or closes it again.
 *
 * [offsetPx] follows the finger from 0 to [fullPx], the height of the search bar, then stretches past it.
 */
@Stable
internal class SearchPullState {
    var offsetPx by mutableFloatStateOf(0f)
        private set

    var fullPx by mutableFloatStateOf(0f)

    var finishProgress by mutableFloatStateOf(0f)
        private set

    var isFinishing by mutableStateOf(false)
        private set

    val isPastThreshold: Boolean
        get() = offsetPx >= fullPx * PullThreshold

    private var animationJob: Job? = null

    /** Applies a finger [delta] and returns the portion actually used. */
    fun drag(delta: Float): Float {
        animationJob?.cancel()

        val pull = SearchPullGestures.pull(offsetPx, fullPx)
        val target = (pull + delta).coerceAtLeast(0f)
        offsetPx = SearchPullGestures.offset(target, fullPx)

        return target - pull
    }

    /** Springs the content back into place unless a new drag catches it. */
    suspend fun springBack() {
        if (offsetPx == 0f) return

        // A drag cancels only this child job, so caught content returns here normally.
        coroutineScope {
            animationJob = launch {
                animate(initialValue = offsetPx, targetValue = 0f) { value, _ -> offsetPx = value }
            }
        }
    }

    /**
     * Springs the content to [targetPx], carrying on with the finger's [releaseVelocity], while [finishProgress] runs
     * to 1. Returns false if [reset] stopped it first.
     */
    suspend fun finish(
        targetPx: Float,
        releaseVelocity: Float = 0f,
        dampingRatio: Float = Spring.DampingRatioNoBouncy,
    ): Boolean {
        if (isFinishing) return false

        isFinishing = true
        animationJob?.cancel()
        val velocity = SearchPullGestures.barVelocity(releaseVelocity, offsetPx, fullPx)

        coroutineScope {
            animationJob = launch {
                launch {
                    animate(
                        initialValue = offsetPx,
                        targetValue = targetPx,
                        initialVelocity = velocity,
                        animationSpec = spring(
                            dampingRatio = dampingRatio,
                            stiffness = Spring.StiffnessMediumLow,
                            visibilityThreshold = 0.5f,
                        ),
                    ) { value, _ -> offsetPx = value }
                }

                animate(
                    initialValue = 0f,
                    targetValue = 1f,
                    animationSpec = spring(stiffness = Spring.StiffnessMediumLow),
                ) { progress, _ -> finishProgress = progress }
            }
        }

        return isFinishing
    }

    fun reset() {
        animationJob?.cancel()
        offsetPx = 0f
        finishProgress = 0f
        isFinishing = false
    }
}

@Composable
internal fun rememberSearchPullState(): SearchPullState = remember { SearchPullState() }

/**
 * Feeds [state] the drags the content underneath can't use and calls [onPulledPast] with the finger's downward
 * velocity when released past the threshold.
 *
 * Only a drag that never scrolled a list counts; one that scrolled first can run on into the pull.
 */
@Composable
internal fun rememberSearchPullConnection(
    state: SearchPullState,
    onPulledPast: suspend (releaseVelocity: Float) -> Unit,
    onPullStarted: () -> Unit = {},
): NestedScrollConnection {
    val currentOnPulledPast by rememberUpdatedState(onPulledPast)
    val currentOnPullStarted by rememberUpdatedState(onPullStarted)
    val haptics = LocalHapticFeedback.current

    return remember(state, haptics) {
        object : NestedScrollConnection {
            private var isPulling = false
            private var hasScrolledList = false
            private var isPulledPast = false
            private var releaseVelocity = 0f
            private var hasClicked = false

            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                // Once a pull plays out, nothing on the screen moves any more.
                if (state.isFinishing) return available

                // Dragging up: undo the pull before a list starts scrolling.
                if (available.y >= 0f) return Offset.Zero

                val consumed = state.drag(available.y)
                if (source == NestedScrollSource.UserInput) clickOnReachingThreshold()

                return Offset(0f, consumed)
            }

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                // A fling that reaches the top ends in the list's overscroll instead of pulling.
                if (source != NestedScrollSource.UserInput) return Offset.Zero

                if (consumed.y != 0f) hasScrolledList = true

                if (available.y <= 0f) return Offset.Zero

                if (!isPulling) {
                    isPulling = true
                    currentOnPullStarted()
                }

                val consumed = state.drag(available.y)
                clickOnReachingThreshold()

                return Offset(0f, consumed)
            }

            override suspend fun onPreFling(available: Velocity): Velocity {
                if (state.isFinishing) return available

                isPulledPast = isPastThreshold()
                isPulling = false
                hasScrolledList = false
                hasClicked = false

                // A downward fling goes into the finishing spring instead of stretching a list underneath.
                releaseVelocity = if (isPulledPast) available.y.coerceAtLeast(0f) else 0f

                return Velocity(0f, releaseVelocity)
            }

            override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
                // An upward flick can still push the content back below the threshold.
                val finishes = isPulledPast && state.isPastThreshold
                isPulledPast = false

                if (finishes) {
                    currentOnPulledPast(releaseVelocity)
                } else if (!state.isFinishing) {
                    state.springBack()
                }

                return Velocity.Zero
            }

            private fun isPastThreshold(): Boolean = isPulling && !hasScrolledList && state.isPastThreshold

            private fun clickOnReachingThreshold() {
                val isPast = isPastThreshold()
                if (isPast && !hasClicked) haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
                hasClicked = isPast
            }
        }
    }
}
