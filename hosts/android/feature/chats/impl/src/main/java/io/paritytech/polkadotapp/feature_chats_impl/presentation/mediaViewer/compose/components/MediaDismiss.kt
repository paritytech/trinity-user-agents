package io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.VisibilityThreshold
import androidx.compose.animation.core.spring
import androidx.compose.foundation.gestures.draggable2D
import androidx.compose.foundation.gestures.rememberDraggable2DState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import kotlin.math.hypot
import kotlin.math.roundToInt

// Moves and resizes the media's layout bounds rather than its pixels, so a shared-element morph started
// mid-gesture begins exactly where the media is drawn.
@Stable
internal class MediaDismissState(
    private val fadeDistancePx: Float,
    aspectRatio: Float?,
    private val fitsMediaAtRest: Boolean
) {
    var aspectRatio by mutableStateOf(aspectRatio)
    var closingBounds by mutableStateOf<Rect?>(null)
    var isDragging by mutableStateOf(false)
        private set

    val drag = Animatable(Offset.Zero, Offset.VectorConverter)

    val progress: Float
        get() = (drag.value.getDistance() / fadeDistancePx).coerceIn(0f, 1f)

    fun onDragStart() {
        isDragging = true
    }

    fun onDragStop() {
        isDragging = false
    }

    fun shouldDismiss(velocity: Velocity, minFlingVelocityPx: Float): Boolean {
        val offset = drag.value
        val isThrownBack = offset.x * velocity.x + offset.y * velocity.y < 0f &&
            hypot(velocity.x, velocity.y) > minFlingVelocityPx
        val projected = offset + Offset(projectMomentum(velocity.x), projectMomentum(velocity.y))

        return !isThrownBack && projected.getDistance() / fadeDistancePx >= DISMISS_PROGRESS_THRESHOLD
    }

    fun boundsIn(viewport: Size): Rect? {
        val closing = closingBounds
        return when {
            closing != null -> closing
            !isDragging && drag.value == Offset.Zero -> if (fitsMediaAtRest && aspectRatio != null) {
                fitAspectRatio(aspectRatio, viewport)
            } else {
                null
            }
            else -> {
                val fitted = fitAspectRatio(aspectRatio, viewport)
                val scale = 1f - progress * MAX_DRAG_SHRINK
                val size = Size(fitted.width * scale, fitted.height * scale)
                val center = fitted.center
                Rect(offset = Offset(center.x - size.width / 2f, center.y - size.height / 2f), size = size)
            }
        }
    }

    // Exponential deceleration as iOS projects flicks; slightly snappier than its 0.998 scroll rate so a slow release
    // does not dismiss by accident.
    private fun projectMomentum(velocityPxPerSecond: Float): Float {
        return velocityPxPerSecond / MILLIS_PER_SECOND * DECELERATION_RATE / (1f - DECELERATION_RATE)
    }

    companion object {
        val DISMISS_FADE_DISTANCE = 200.dp
        val MIN_FLING_VELOCITY_PER_SECOND = 125.dp

        private const val DISMISS_PROGRESS_THRESHOLD = 0.5f
        private const val MAX_DRAG_SHRINK = 0.3f
        private const val DECELERATION_RATE = 0.995f
        private const val MILLIS_PER_SECOND = 1000f
    }
}

internal fun fitAspectRatio(aspectRatio: Float?, viewport: Size): Rect {
    if (aspectRatio == null || aspectRatio <= 0f) return Rect(Offset.Zero, viewport)

    val viewportRatio = viewport.width / viewport.height
    val size = if (aspectRatio > viewportRatio) {
        Size(viewport.width, viewport.width / aspectRatio)
    } else {
        Size(viewport.height * aspectRatio, viewport.height)
    }
    return Rect(offset = Offset((viewport.width - size.width) / 2f, (viewport.height - size.height) / 2f), size = size)
}

@Composable
internal fun rememberMediaDismissState(key: Any, aspectRatio: Float?, fitsMediaAtRest: Boolean): MediaDismissState {
    val fadeDistancePx = with(LocalDensity.current) { MediaDismissState.DISMISS_FADE_DISTANCE.toPx() }
    return remember(key, fadeDistancePx) { MediaDismissState(fadeDistancePx, aspectRatio, fitsMediaAtRest) }
}

@Composable
internal fun Modifier.mediaDismissDrag(
    state: MediaDismissState,
    onDismiss: (Velocity) -> Unit
): Modifier {
    val scope = rememberCoroutineScope()
    val currentOnDismiss by rememberUpdatedState(onDismiss)
    val minFlingVelocityPx = with(LocalDensity.current) { MediaDismissState.MIN_FLING_VELOCITY_PER_SECOND.toPx() }
    val draggableState = rememberDraggable2DState { delta ->
        scope.launch { state.drag.snapTo(state.drag.value + delta) }
    }

    return draggable2D(
        state = draggableState,
        onDragStarted = { state.onDragStart() },
        onDragStopped = { velocity ->
            scope.launch {
                state.onDragStop()
                if (state.shouldDismiss(velocity, minFlingVelocityPx)) {
                    currentOnDismiss(velocity)
                } else {
                    state.drag.animateTo(Offset.Zero, SNAP_BACK_SPRING, initialVelocity = Offset(velocity.x, velocity.y))
                }
            }
        }
    )
}

internal fun Modifier.mediaDismissLayout(state: MediaDismissState): Modifier = this
    .layout { measurable, constraints ->
        val viewport = Size(constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat())
        val bounds = state.boundsIn(viewport)

        if (bounds == null) {
            val placeable = measurable.measure(constraints)
            layout(placeable.width, placeable.height) { placeable.place(0, 0) }
        } else {
            val placeable = measurable.measure(
                Constraints.fixed(bounds.width.roundToInt().coerceAtLeast(1), bounds.height.roundToInt().coerceAtLeast(1))
            )
            layout(constraints.maxWidth, constraints.maxHeight) {
                placeable.place(bounds.left.roundToInt(), bounds.top.roundToInt())
            }
        }
    }
    // Placed like a scroll offset, so a shared-element morph that is still running moves with the finger at once
    // instead of animating towards it.
    .layout { measurable, constraints ->
        val placeable = measurable.measure(constraints)
        layout(placeable.width, placeable.height) {
            withMotionFrameOfReferencePlacement {
                placeable.place(state.drag.value.x.roundToInt(), state.drag.value.y.roundToInt())
            }
        }
    }

private val SNAP_BACK_SPRING = spring(
    dampingRatio = 0.8f,
    stiffness = Spring.StiffnessMediumLow,
    visibilityThreshold = Offset.VisibilityThreshold
)
