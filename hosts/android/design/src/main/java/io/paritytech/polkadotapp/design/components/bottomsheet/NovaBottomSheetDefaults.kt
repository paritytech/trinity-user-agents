package io.paritytech.polkadotapp.design.components.bottomsheet

import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.graphics.Shape
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

object NovaBottomSheetDefaults {
    const val STEP_TRANSITION_EXIT_DURATION = 90
    const val STEP_TRANSITION_ENTER_DURATION = 220

    // A sheet sits at the same inset as bottom bars such as the chat input, whose corners are this round.
    // A rounder sheet leaves those corners showing behind its own.
    val shape: Shape
        @Composable
        @ReadOnlyComposable
        get() = PolkadotTheme.shapes.large

    val PAGE_TRANSITION_SPEC = fadeIn(
        animationSpec = tween(
            durationMillis = STEP_TRANSITION_ENTER_DURATION,
            delayMillis = STEP_TRANSITION_EXIT_DURATION
        )
    ) togetherWith fadeOut(animationSpec = tween(STEP_TRANSITION_EXIT_DURATION))
}
