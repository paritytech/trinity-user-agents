package io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.Velocity
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MediaDismissStateTest {
    private val state = MediaDismissState(fadeDistancePx = FADE_DISTANCE_PX, aspectRatio = 1f, fitsMediaAtRest = false)

    @Test
    fun `dismisses when released slowly past the threshold`() = runTest {
        state.withDragOffset(PAST_THRESHOLD)

        assertTrue(state.shouldDismiss(Velocity.Zero, MIN_FLING_VELOCITY_PX))
    }

    @Test
    fun `snaps back when released slowly before the threshold`() = runTest {
        state.withDragOffset(BEFORE_THRESHOLD)

        assertFalse(state.shouldDismiss(Velocity.Zero, MIN_FLING_VELOCITY_PX))
    }

    @Test
    fun `dismisses when a short flick projects past the threshold`() = runTest {
        state.withDragOffset(SHORT_DRAG)

        assertTrue(state.shouldDismiss(Velocity(0f, FLING_VELOCITY_PX), MIN_FLING_VELOCITY_PX))
    }

    @Test
    fun `snaps back when thrown towards the centre from far out`() = runTest {
        state.withDragOffset(FAR_DRAG)

        assertFalse(state.shouldDismiss(Velocity(0f, -FLING_VELOCITY_PX), MIN_FLING_VELOCITY_PX))
    }

    @Test
    fun `dismisses when drifting back slower than a fling from far out`() = runTest {
        state.withDragOffset(FAR_DRAG)

        assertTrue(state.shouldDismiss(Velocity(0f, -SLOW_VELOCITY_PX), MIN_FLING_VELOCITY_PX))
    }

    private suspend fun MediaDismissState.withDragOffset(y: Float) {
        drag.snapTo(Offset(0f, y))
    }

    companion object {
        private const val FADE_DISTANCE_PX = 200f
        private const val MIN_FLING_VELOCITY_PX = 300f
        private const val FLING_VELOCITY_PX = 1500f
        private const val SLOW_VELOCITY_PX = 100f

        private const val PAST_THRESHOLD = 120f
        private const val BEFORE_THRESHOLD = 50f
        private const val SHORT_DRAG = 30f
        private const val FAR_DRAG = 150f
    }
}
