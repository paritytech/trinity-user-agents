package io.paritytech.polkadotapp.feature_chats_api.presentation.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.progress.NovaCircularProgressIndicator
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import kotlinx.coroutines.delay
import kotlin.time.Duration.Companion.seconds

// A load that ends within this shows no spinner at all, so a quick one does not flash.
private val SPINNER_DELAY = 1.seconds
private val SPINNER_SIZE = 24.dp
private val SPINNER_STROKE_WIDTH = 2.dp

/** The spinner of loading chat content. It keeps its space while not [visible], and never shows in its first second. */
@Composable
fun ChatLoadingSpinner(
    visible: Boolean,
    modifier: Modifier = Modifier,
) {
    val delayPassed by produceState(initialValue = false) {
        delay(SPINNER_DELAY)
        value = true
    }

    Box(modifier = modifier.size(SPINNER_SIZE)) {
        if (visible && delayPassed) {
            NovaCircularProgressIndicator(
                modifier = Modifier.size(SPINNER_SIZE),
                color = PolkadotTheme.colors.fg.secondary,
                strokeWidth = SPINNER_STROKE_WIDTH,
            )
        }
    }
}
