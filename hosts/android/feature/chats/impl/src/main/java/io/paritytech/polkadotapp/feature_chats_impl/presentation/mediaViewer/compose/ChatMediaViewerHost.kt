package io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.BoundsTransform
import androidx.compose.animation.SharedTransitionLayout
import androidx.compose.animation.SharedTransitionScope
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.VisibilityThreshold
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.addOutline
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.util.lerp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.common.presentation.notification.rememberAppNotifier
import io.paritytech.polkadotapp.common.presentation.screens.ObserveViewModelEvents
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.compose.components.messages.components.ChatBubbleCorners
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.ChatMediaViewerViewModel
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components.ChatMediaViewerOverlay
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components.FollowDeviceRotationEffect
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components.HideKeyboardEffect
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components.SystemBarsVisibilityEffect
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components.fitAspectRatio
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.compose.components.rememberHasLanded

private const val MEDIA_FADE_DURATION_MS = 300
private const val MEDIA_MORPH_STIFFNESS = Spring.StiffnessMediumLow
private const val MEDIA_PROGRESS_VISIBILITY_THRESHOLD = 0.001f
private const val CONTROLS_Z_INDEX_IN_OVERLAY = 1f

// The corner progress shares this spring with the bounds, so the corners finish exactly when the size does.
private val MEDIA_BOUNDS_TRANSFORM = BoundsTransform { _, _ ->
    spring(
        dampingRatio = Spring.DampingRatioNoBouncy,
        stiffness = MEDIA_MORPH_STIFFNESS,
        visibilityThreshold = Rect.VisibilityThreshold
    )
}

private val MEDIA_FADE = tween<Float>(durationMillis = MEDIA_FADE_DURATION_MS)

private val MEDIA_PROGRESS_SPRING = spring(
    dampingRatio = Spring.DampingRatioNoBouncy,
    stiffness = MEDIA_MORPH_STIFFNESS,
    visibilityThreshold = MEDIA_PROGRESS_VISIBILITY_THRESHOLD
)

internal class ChatMediaViewerLink(
    val sharedTransitionScope: SharedTransitionScope,
    val viewedMessageId: ChatMessageId?,
    val landedMessageId: ChatMessageId?,
    val morphingMessageId: ChatMessageId?,
    val cornerScale: () -> Float?,
    val open: (ChatMessageUiModel.Multimedia, ChatBubbleCorners) -> Unit
)

// Media flying back from the viewer is cut where the feed cuts its bubbles and where the input covers them, so it
// slides under the toolbar and the input. For media that starts over either one the cut moves in from the media's own
// edge during the flight, so none of it vanishes at release.
internal class ChatMediaFeedClip(private val landingProgress: () -> Float?) : SharedTransitionScope.OverlayClip {
    var overlayCoordinates: LayoutCoordinates? = null
    var feedCoordinates: LayoutCoordinates? = null
    var footerCoordinates: LayoutCoordinates? = null
    var footerLayer: GraphicsLayer? = null

    // Measured in the same frame right before the media is drawn for the overlay, in the media's own coordinates.
    var footerCutLayer: GraphicsLayer? = null
        private set
    var footerCutOffset: Offset = Offset.Zero
        private set
    var footerCutEdge: Float = 0f
        private set

    private val overlayClipPath = Path()

    private var startTopEdge: Float? = null
    private var startFooterEdge: Float? = null
    private var startProgress: Float? = null

    fun reset() {
        startTopEdge = null
        startFooterEdge = null
        startProgress = null
        footerCutLayer = null
    }

    override fun getClipPath(
        sharedContentState: SharedTransitionScope.SharedContentState,
        bounds: Rect,
        layoutDirection: LayoutDirection,
        density: Density
    ): Path? {
        footerCutLayer = null
        val overlay = overlayCoordinates?.takeIf { it.isAttached } ?: return null
        val feed = feedCoordinates?.takeIf { it.isAttached } ?: return null
        val progress = landingProgress() ?: return null
        val fromProgress = startProgress ?: progress.also { startProgress = it }
        val flight = if (fromProgress < 1f) ((progress - fromProgress) / (1f - fromProgress)).coerceIn(0f, 1f) else 1f

        val feedTop = overlay.localBoundingBoxOf(feed).top
        val topEdge = lerp(startTopEdge ?: minOf(feedTop, bounds.top).also { startTopEdge = it }, feedTop, flight)

        val footer = footerCoordinates?.takeIf { it.isAttached }
        val layer = footerLayer
        if (footer != null && layer != null) {
            val footerBounds = overlay.localBoundingBoxOf(footer)
            val from = startFooterEdge ?: maxOf(footerBounds.top, bounds.bottom).also { startFooterEdge = it }
            footerCutLayer = layer
            footerCutOffset = footerBounds.topLeft - bounds.topLeft
            footerCutEdge = lerp(from, footerBounds.top, flight) - bounds.top
        }

        overlayClipPath.rewind()
        overlayClipPath.addRect(Rect(0f, topEdge, overlay.size.width.toFloat(), overlay.size.height.toFloat()))
        return overlayClipPath
    }
}

internal val LocalChatMediaViewer = compositionLocalOf<ChatMediaViewerLink?> { null }

// Separate from the link, which changes with every open and close, so the feed and the input don't recompose with it.
internal val LocalChatMediaFeedClip = compositionLocalOf<ChatMediaFeedClip?> { null }

internal fun chatMediaMemoryCacheKey(image: Uri): String = "chat_media_preview:$image"

private data class MorphingMedia(val messageId: ChatMessageId, val corners: ChatBubbleCorners)

@Composable
internal fun ChatMediaViewerHost(content: @Composable () -> Unit) {
    val viewModel = hiltViewModel<ChatMediaViewerViewModel>()

    ObserveViewModelEvents(viewModel, rememberAppNotifier())

    val state by viewModel.state.collectAsStateWithLifecycle()
    val viewedMessageId = state?.messageId
    var morphingMedia by remember { mutableStateOf<MorphingMedia?>(null) }

    val openProgress = animateFloatAsState(
        targetValue = if (state != null) 1f else 0f,
        animationSpec = MEDIA_PROGRESS_SPRING,
        label = "ChatMediaViewerOpenProgress"
    )

    SharedTransitionLayout {
        val cornerScale = remember(this) {
            { if (isTransitionActive) 1f - openProgress.value else null }
        }
        val feedClip = remember(cornerScale) { ChatMediaFeedClip(landingProgress = cornerScale) }
        val hasLanded = key(viewedMessageId) {
            rememberHasLanded(isOpen = viewedMessageId != null, isMorphing = { isTransitionActive })
        }
        val landedMessageId = viewedMessageId.takeIf { hasLanded }
        val link = remember(this, viewedMessageId, landedMessageId, morphingMedia, cornerScale) {
            ChatMediaViewerLink(
                sharedTransitionScope = this,
                viewedMessageId = viewedMessageId,
                landedMessageId = landedMessageId,
                morphingMessageId = morphingMedia?.messageId,
                cornerScale = cornerScale,
                open = { message, corners ->
                    feedClip.reset()
                    morphingMedia = MorphingMedia(message.id, corners)
                    viewModel.onMediaClick(message)
                }
            )
        }

        Box(
            modifier = Modifier
                .fillMaxSize()
                .onPlaced { feedClip.overlayCoordinates = it }
        ) {
            CompositionLocalProvider(LocalChatMediaViewer provides link, LocalChatMediaFeedClip provides feedClip) {
                content()
            }

            // Without a fixed size the closed (empty) state measures 0x0 and the background grows out of the top-left corner.
            AnimatedContent(
                modifier = Modifier.fillMaxSize(),
                targetState = state,
                contentKey = { it?.messageId },
                transitionSpec = {
                    (fadeIn(MEDIA_FADE) togetherWith fadeOut(MEDIA_FADE)) using null
                },
                label = "ChatMediaViewer"
            ) { viewerState ->
                if (viewerState != null) {
                    val sharedContentState = rememberSharedContentState(chatMediaSharedKey(viewerState.messageId))
                    val corners = morphingMedia?.takeIf { it.messageId == viewerState.messageId }?.corners

                    ChatMediaViewerOverlay(
                        modifier = Modifier.fillMaxSize(),
                        state = viewerState,
                        mediaModifier = Modifier.sharedElement(
                            sharedContentState = sharedContentState,
                            animatedVisibilityScope = this@AnimatedContent,
                            boundsTransform = MEDIA_BOUNDS_TRANSFORM
                        ),
                        // The morphing media is drawn in the transition overlay, so the controls join it on top to stay visible.
                        controlsModifier = Modifier
                            .renderInSharedTransitionScopeOverlay(zIndexInOverlay = CONTROLS_Z_INDEX_IN_OVERLAY)
                            .animateEnterExit(enter = fadeIn(MEDIA_FADE), exit = fadeOut(MEDIA_FADE)),
                        mediaCornerShape = { corners?.let { cornerScale()?.let(it::toShape) } },
                        isMediaMorphing = { isTransitionActive },
                        isOpen = state?.messageId == viewerState.messageId,
                        onViewerClick = viewModel::onViewerClick,
                        onControlsVisibilityChange = viewModel::onControlsVisibilityChange,
                        onBackClick = viewModel::onCloseClick,
                        onDragDismiss = { velocity ->
                            sharedContentState.prepareTransitionWithInitialVelocity(velocity)
                            viewModel.onCloseClick()
                        },
                        onSaveClick = viewModel::onSaveClick,
                        onShareClick = viewModel::onShareClick
                    )
                }
            }
        }
    }

    state?.let {
        SystemBarsVisibilityEffect(visible = it.controlsVisible)
        FollowDeviceRotationEffect()
        HideKeyboardEffect()
    }

    BackHandler(enabled = state != null, onBack = viewModel::onCloseClick)
}

@Composable
internal fun Modifier.chatMediaSharedElement(messageId: ChatMessageId, corners: ChatBubbleCorners): Modifier {
    val link = LocalChatMediaViewer.current
    val feedClip = LocalChatMediaFeedClip.current

    return if (link == null || feedClip == null) {
        this
    } else {
        with(link.sharedTransitionScope) {
            // While the viewer rests on the media the bubble leaves the transition, so closing adds it back as a new
            // shared element. Compose starts a new element's morph in the same frame, whereas flipping the visibility
            // of one that stayed can settle a frame early and snap the media into the bubble.
            val sharedElement = if (link.landedMessageId == messageId) {
                Modifier.alpha(0f)
            } else {
                Modifier.sharedElementWithCallerManagedVisibility(
                    sharedContentState = rememberSharedContentState(chatMediaSharedKey(messageId)),
                    visible = link.viewedMessageId != messageId,
                    boundsTransform = MEDIA_BOUNDS_TRANSFORM,
                    clipInOverlayDuringTransition = feedClip
                )
            }

            val isMorphing = { link.cornerScale() != null && link.morphingMessageId == messageId }

            this@chatMediaSharedElement
                .then(sharedElement)
                .mediaCornerClip(
                    shape = { link.cornerScale()?.takeIf { link.morphingMessageId == messageId }?.let(corners::toShape) }
                )
                .mediaFooterCut(feedClip = feedClip, isCutting = isMorphing)
        }
    }
}

@Composable
internal fun Modifier.chatMediaFeedViewport(): Modifier {
    val feedClip = LocalChatMediaFeedClip.current

    return if (feedClip == null) this else onPlaced { feedClip.feedCoordinates = it }
}

// Records the input floating over the feed, so media flying back can be erased exactly where the input covers it.
@Composable
internal fun Modifier.chatMediaFeedFooter(): Modifier {
    val feedClip = LocalChatMediaFeedClip.current
    val layer = rememberGraphicsLayer()

    return if (feedClip == null) {
        this
    } else {
        this
            .onPlaced {
                feedClip.footerCoordinates = it
                feedClip.footerLayer = layer
            }
            .drawWithContent {
                layer.record { this@drawWithContent.drawContent() }
                drawLayer(layer)
            }
    }
}

// The input has gaps the bubbles show through, so instead of a clip the media is erased by as much as the input covers.
private fun Modifier.mediaFooterCut(feedClip: ChatMediaFeedClip, isCutting: () -> Boolean): Modifier {
    val layerPaint = Paint()
    val erasePaint = Paint().apply { blendMode = BlendMode.DstOut }

    return drawWithContent {
        val footerLayer = feedClip.footerCutLayer?.takeIf { isCutting() }
        if (footerLayer == null) {
            drawContent()
        } else {
            drawIntoCanvas { canvas ->
                canvas.saveLayer(size.toRect(), layerPaint)
                drawContent()
                canvas.saveLayer(size.toRect(), erasePaint)
                clipRect(top = feedClip.footerCutEdge) {
                    translate(feedClip.footerCutOffset.x, feedClip.footerCutOffset.y) { drawLayer(footerLayer) }
                }
                canvas.restore()
                canvas.restore()
            }
        }
    }
}

// Applied inside the shared element so the clip is part of what is drawn while the media flies between bubble and viewer.
internal fun Modifier.mediaCornerClip(
    shape: () -> Shape?,
    aspectRatio: () -> Float? = { null }
): Modifier = drawWithContent {
    val clipShape = shape()
    if (clipShape == null) {
        drawContent()
    } else {
        val visibleRect = fitAspectRatio(aspectRatio(), size)
        val outline = clipShape.createOutline(visibleRect.size, layoutDirection, this)
        val clip = Path().apply {
            addOutline(outline)
            translate(visibleRect.topLeft)
        }
        clipPath(clip) { this@drawWithContent.drawContent() }
    }
}

private fun chatMediaSharedKey(messageId: ChatMessageId) = "chat_media:$messageId"
