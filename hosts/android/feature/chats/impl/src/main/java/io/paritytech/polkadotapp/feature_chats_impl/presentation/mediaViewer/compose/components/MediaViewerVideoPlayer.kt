package io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components

import android.net.Uri
import androidx.annotation.OptIn
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import androidx.media3.common.listen
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.compose.ContentFrame
import androidx.media3.ui.compose.SURFACE_TYPE_TEXTURE_VIEW
import io.paritytech.polkadotapp.common.presentation.compose.video.rememberExoPlayer
import io.paritytech.polkadotapp.common.presentation.compose.video.toDefaultMediaSource
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.milliseconds

// Without a morph to wait for (e.g. the bubble is off screen), landing must not wait either.
private val MORPH_START_TIMEOUT = 100.milliseconds

@Composable
internal fun rememberHasLanded(isOpen: Boolean, isMorphing: () -> Boolean): Boolean {
    var hasLanded by remember { mutableStateOf(false) }
    val currentIsOpen by rememberUpdatedState(isOpen)
    val currentIsMorphing by rememberUpdatedState(isMorphing)

    LaunchedEffect(Unit) {
        withTimeoutOrNull(MORPH_START_TIMEOUT) {
            snapshotFlow { currentIsMorphing() }.first { it }
        }
        snapshotFlow { currentIsMorphing() }.first { !it }
        hasLanded = currentIsOpen
    }

    return hasLanded
}

@OptIn(UnstableApi::class)
@Composable
internal fun MediaViewerVideoFrame(modifier: Modifier, player: Player) {
    // A SurfaceView is composited by the system at its final position and would flash black during the morph.
    ContentFrame(
        modifier = modifier.fillMaxSize(),
        player = player,
        surfaceType = SURFACE_TYPE_TEXTURE_VIEW,
        contentScale = ContentScale.Fit,
        shutter = {}
    )
}

@Composable
internal fun rememberViewerPlayer(media: Uri, onVideoAspectRatio: (Float) -> Unit): Player {
    val context = LocalContext.current
    val mediaSource = remember(media) { media.toDefaultMediaSource(context) }
    val player = rememberExoPlayer(mediaSource = mediaSource, playWhenReady = true)
    val currentOnVideoAspectRatio by rememberUpdatedState(onVideoAspectRatio)

    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) {
        player.pause()
    }

    LaunchedEffect(player) {
        player.listen { events ->
            if (events.contains(Player.EVENT_VIDEO_SIZE_CHANGED)) {
                videoSize.aspectRatioOrNull()?.let(currentOnVideoAspectRatio)
            }
        }
    }

    return player
}

private fun VideoSize.aspectRatioOrNull(): Float? {
    return if (width > 0 && height > 0) width * pixelWidthHeightRatio / height else null
}
