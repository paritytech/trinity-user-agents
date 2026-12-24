package io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components

import android.content.Context
import android.content.pm.ActivityInfo
import android.net.Uri
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsIgnoringVisibility
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.Velocity
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.Player
import coil.imageLoader
import coil.memory.MemoryCache
import coil.request.ImageRequest
import io.paritytech.polkadotapp.common.presentation.compose.video.VideoPlayerControlsContainer
import io.paritytech.polkadotapp.design.components.avatar.AvatarUiModel
import io.paritytech.polkadotapp.design.components.avatar.Mock
import io.paritytech.polkadotapp.design.components.avatar.PolkadotAvatar
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.Download
import io.paritytech.polkadotapp.design.components.icon.vectors.ShareAndroid
import io.paritytech.polkadotapp.design.components.image.NovaAsyncImage
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.topbar.PolkadotTopBar
import io.paritytech.polkadotapp.design.components.topbar.rememberTopBarAction
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.design.utils.KeepScreenOn
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.MediaType
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.chatMediaMemoryCacheKey
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.mediaCornerClip
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.models.ChatMediaViewerUiState
import kotlinx.collections.immutable.persistentListOf
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import me.saket.telephoto.ExperimentalTelephotoApi
import me.saket.telephoto.zoomable.OverzoomEffect
import me.saket.telephoto.zoomable.Viewport
import me.saket.telephoto.zoomable.ZoomLimit
import me.saket.telephoto.zoomable.ZoomSpec
import me.saket.telephoto.zoomable.coil.ZoomableAsyncImage
import me.saket.telephoto.zoomable.rememberZoomableImageState
import me.saket.telephoto.zoomable.rememberZoomableState
import me.saket.telephoto.zoomable.spatial.CoordinateSpace
import io.paritytech.polkadotapp.common.R as RCommon

private const val TOP_BAR_BACKGROUND_ALPHA = 0.85f
private const val PINCH_TO_CLOSE_ZOOM = 0.65f

// Matches the default fade of the controls so the background and the top bar change together.
private val BACKGROUND_COLOR_SPRING = spring<Color>(stiffness = Spring.StiffnessMediumLow)

// Below the minimum the photo follows the fingers 1:1 instead of rubber-banding, so pinching it smaller reads as closing.
private val MEDIA_ZOOM_SPEC = ZoomSpec(
    maximum = ZoomLimit(factor = 2f, overzoomEffect = OverzoomEffect.RubberBanding),
    minimum = ZoomLimit(factor = 1f, overzoomEffect = OverzoomEffect.NoLimits)
)

@Composable
internal fun ChatMediaViewerOverlay(
    modifier: Modifier,
    state: ChatMediaViewerUiState,
    mediaModifier: Modifier,
    controlsModifier: Modifier,
    mediaCornerShape: () -> Shape?,
    isMediaMorphing: () -> Boolean,
    isOpen: Boolean,
    onViewerClick: () -> Unit,
    onControlsVisibilityChange: (Boolean) -> Unit,
    onBackClick: () -> Unit,
    onDragDismiss: (Velocity) -> Unit,
    onSaveClick: () -> Unit,
    onShareClick: () -> Unit
) {
    val context = LocalContext.current
    val previewRequest = remember(state.media) {
        ImageRequest.Builder(context)
            .data(state.media)
            .placeholderMemoryCacheKey(chatMediaMemoryCacheKey(state.media))
            .build()
    }
    val aspectRatio = state.aspectRatio ?: remember(state.media) { context.cachedPreviewAspectRatio(state.media) }
    val dismissState = rememberMediaDismissState(
        key = state.messageId,
        aspectRatio = aspectRatio,
        fitsMediaAtRest = state.mediaType == MediaType.VIDEO
    )
    // Media sits on plain black; the theme colour only comes in with the controls.
    val backgroundColor by animateColorAsState(
        targetValue = if (state.controlsVisible) PolkadotTheme.colors.bg.surface.main else Color.Black,
        animationSpec = BACKGROUND_COLOR_SPRING,
        label = "MediaViewerBackground"
    )
    val dismissibleMediaModifier = Modifier
        .mediaDismissLayout(dismissState)
        .then(mediaModifier)
        .mediaCornerClip(shape = mediaCornerShape, aspectRatio = { dismissState.aspectRatio })

    Box(modifier = modifier) {
        PolkadotSurface(
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer { alpha = 1f - dismissState.progress },
            color = backgroundColor
        ) {}

        Box(
            modifier = Modifier
                .fillMaxSize()
                .mediaDismissDrag(dismissState, onDismiss = onDragDismiss)
        ) {
            when (state.mediaType) {
                MediaType.IMAGE -> MediaViewerImage(
                    modifier = dismissibleMediaModifier.fillMaxSize(),
                    imageRequest = previewRequest,
                    dismissState = dismissState,
                    onTap = onViewerClick,
                    onPinchToClose = onBackClick
                )

                MediaType.VIDEO -> MediaViewerVideo(
                    modifier = Modifier.fillMaxSize(),
                    frameModifier = dismissibleMediaModifier.fillMaxSize(),
                    media = state.media,
                    posterRequest = previewRequest,
                    dismissState = dismissState,
                    isOpen = isOpen,
                    isMorphing = isMediaMorphing,
                    onControlsVisibilityChange = onControlsVisibilityChange
                )
            }
        }

        AnimatedVisibility(
            modifier = controlsModifier.graphicsLayer { alpha = 1f - dismissState.progress },
            visible = state.controlsVisible,
            enter = fadeIn(),
            exit = fadeOut()
        ) {
            MediaViewerTopBar(
                state = state,
                onBackClick = onBackClick,
                onSaveClick = onSaveClick,
                onShareClick = onShareClick
            )
        }
    }
}

@OptIn(ExperimentalTelephotoApi::class)
@Composable
private fun MediaViewerImage(
    modifier: Modifier,
    imageRequest: ImageRequest,
    dismissState: MediaDismissState,
    onTap: () -> Unit,
    onPinchToClose: () -> Unit
) {
    val zoomableState = rememberZoomableState(zoomSpec = MEDIA_ZOOM_SPEC)
    val currentOnPinchToClose by rememberUpdatedState(onPinchToClose)

    LaunchedEffect(zoomableState) {
        snapshotFlow { zoomableState.contentTransformation.scaleMetadata.userZoom.takeIf { zoomableState.zoomFraction != null } }
            .filterNotNull()
            .first { it < PINCH_TO_CLOSE_ZOOM }

        dismissState.closingBounds = with(zoomableState.coordinateSystem) {
            contentBounds(clipToViewport = false).rectIn(CoordinateSpace.Viewport)
        }
        zoomableState.resetZoom(animationSpec = snap())
        currentOnPinchToClose()
    }

    ZoomableAsyncImage(
        modifier = modifier,
        model = imageRequest,
        contentDescription = null,
        state = rememberZoomableImageState(zoomableState),
        onClick = { onTap() }
    )
}

// Only the poster morphs; creating the player on the tap frame stalls the animation.
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MediaViewerVideo(
    modifier: Modifier,
    frameModifier: Modifier,
    media: Uri,
    posterRequest: ImageRequest,
    dismissState: MediaDismissState,
    isOpen: Boolean,
    isMorphing: () -> Boolean,
    onControlsVisibilityChange: (Boolean) -> Unit
) {
    val isResting = isOpen && !isMorphing()
    val hasLanded = rememberHasLanded(isOpen = isOpen, isMorphing = isMorphing)
    var isPlaying by remember { mutableStateOf(false) }

    val player = if (hasLanded) rememberViewerPlayer(media, onVideoAspectRatio = { dismissState.aspectRatio = it }) else null
    // On close the player stops and its controls fade out with it, while the frame only hides: detaching the video
    // surface blocks until the decoder lets go of it and would stall the close.
    LaunchedEffect(player, isOpen) {
        when {
            player == null -> Unit
            !isOpen -> player.stop()
            player.playbackState == Player.STATE_IDLE -> player.prepare()
        }
    }

    if (isPlaying) {
        KeepScreenOn()
    }

    VideoPlayerControlsContainer(
        modifier = modifier,
        player = player?.takeIf { isOpen },
        controlsInsets = WindowInsets.navigationBarsIgnoringVisibility,
        onPlayingChanged = { isPlaying = it },
        onControlsVisibilityChange = onControlsVisibilityChange
    ) {
        Box(modifier = frameModifier) {
            NovaAsyncImage(
                modifier = Modifier.fillMaxSize(),
                model = posterRequest,
                contentScale = ContentScale.Crop
            )

            if (player != null) {
                MediaViewerVideoFrame(
                    modifier = Modifier.alpha(if (isResting) 1f else 0f),
                    player = player
                )
            }
        }
    }
}

private fun Context.cachedPreviewAspectRatio(media: Uri): Float? {
    val bitmap = imageLoader.memoryCache?.get(MemoryCache.Key(chatMediaMemoryCacheKey(media)))?.bitmap ?: return null
    return if (bitmap.width > 0 && bitmap.height > 0) bitmap.width.toFloat() / bitmap.height else null
}

@Composable
private fun MediaViewerTopBar(
    state: ChatMediaViewerUiState,
    onBackClick: () -> Unit,
    onSaveClick: () -> Unit,
    onShareClick: () -> Unit
) {
    val saveAction = rememberTopBarAction(action = onSaveClick, icon = NovaIcons.Download)
    val shareAction = rememberTopBarAction(action = onShareClick, icon = NovaIcons.ShareAndroid)
    val actions = remember(saveAction, shareAction) { persistentListOf(saveAction, shareAction) }

    PolkadotSurface(
        modifier = Modifier.fillMaxWidth(),
        color = PolkadotTheme.colors.bg.surface.main.copy(alpha = TOP_BAR_BACKGROUND_ALPHA)
    ) {
        PolkadotTopBar(
            modifier = Modifier.statusBarsPadding(),
            navigationAction = rememberTopBarAction(onBackClick),
            title = state.senderName,
            leadingContent = state.senderAvatar?.let {
                { PolkadotAvatar(model = it, modifier = Modifier.fillMaxSize()) }
            },
            subtitle = stringResource(RCommon.string.chat_media_viewer_date_time, state.sentDate, state.sentTime),
            actions = actions
        )
    }
}

@Composable
internal fun SystemBarsVisibilityEffect(visible: Boolean) {
    val activity = LocalActivity.current
    val controller = remember(activity) {
        activity?.let { WindowCompat.getInsetsController(it.window, it.window.decorView) }
    }

    DisposableEffect(controller) {
        controller?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        onDispose {
            controller?.show(WindowInsetsCompat.Type.systemBars())
            controller?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_DEFAULT
        }
    }

    LaunchedEffect(controller, visible) {
        if (visible) {
            controller?.show(WindowInsetsCompat.Type.systemBars())
        } else {
            controller?.hide(WindowInsetsCompat.Type.systemBars())
        }
    }
}

@Composable
internal fun FollowDeviceRotationEffect() {
    val activity = LocalActivity.current

    DisposableEffect(activity) {
        val previousOrientation = activity?.requestedOrientation
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_FULL_USER
        onDispose {
            previousOrientation?.let { activity.requestedOrientation = it }
        }
    }
}

@Composable
internal fun HideKeyboardEffect() {
    val keyboardController = LocalSoftwareKeyboardController.current

    LaunchedEffect(keyboardController) {
        keyboardController?.hide()
    }
}

@Preview(showBackground = true, backgroundColor = 0xFF000000)
@Composable
private fun MediaViewerTopBarPreview() {
    PolkadotTheme {
        MediaViewerTopBar(
            state = ChatMediaViewerUiState(
                messageId = "preview",
                media = Uri.EMPTY,
                mediaType = MediaType.IMAGE,
                aspectRatio = 1f,
                senderName = "alice.polkadot",
                senderAvatar = AvatarUiModel.Mock.fromName("alice.polkadot"),
                sentDate = "Today",
                sentTime = "16:21",
                controlsVisible = true
            ),
            onBackClick = {},
            onSaveClick = {},
            onShareClick = {}
        )
    }
}
