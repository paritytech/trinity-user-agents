package io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.components.product

import android.webkit.WebView
import androidx.activity.compose.BackHandler
import androidx.compose.animation.EnterExitState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.progress.NovaCircularProgressIndicator
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsLoadProgress
import io.paritytech.polkadotapp.feature_products_api.presentation.spaHost.CardCoverAnswer
import io.paritytech.polkadotapp.feature_products_api.presentation.spaHost.ProductWebViewHost
import io.paritytech.polkadotapp.feature_products_api.presentation.spaHost.SpaHostSession
import io.paritytech.polkadotapp.feature_products_api.presentation.spaHost.rememberProductSafeArea
import io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.PocketTestTags
import io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.ProductFaceBindings
import io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.ShownProduct
import io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.LocalNavAnimatedVisibilityScope
import io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.components.CardCloseDragState
import io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.components.rememberCardCloseDragState
import io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.pocketCardSharedElement
import io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.models.PocketCardUiModel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlin.math.roundToInt
import kotlin.time.Duration.Companion.milliseconds
import io.paritytech.polkadotapp.common.R as RCommon

/**
 * The expanded card: the same card element the list drew, moved to the top, with the product filling
 * the screen under it. The face keeps streaming up here, so the card stays live while it is open.
 */
@Composable
fun ProductPocketCardDetails(
    card: PocketCardUiModel.ProductCard,
    bindings: ProductFaceBindings,
    shownProduct: ShownProduct?,
    startsCovered: Boolean?,
    cardIndex: Int,
    onSettled: () -> Unit,
    onBack: () -> Unit,
) {
    BackHandler { onBack() }

    val fold = rememberExpandedCardFoldState()
    val closeDrag = rememberCardCloseDragState()

    // One WebView per product: a screen still drawn for another card must not take it.
    val session = shownProduct?.takeIf { card.key.launches(it.url) }?.session

    // The product is asked for only once the card has arrived, so its WebView is not built while the
    // card is still travelling. The fold starts after the arrival, so the shared-element transition
    // lands on the card's real bounds; cover returns as the fold starts, so the page is requested
    // while it animates. Applied once: a recreated screen must not cover a card the user has
    // pulled back.
    val arrival = LocalNavAnimatedVisibilityScope.current?.transition
    val arrived = arrival == null || arrival.currentState == EnterExitState.Visible
    val leaving = arrival?.targetState == EnterExitState.PostExit
    var openingCoverApplied by rememberSaveable { mutableStateOf(false) }
    var settled by remember(leaving) { mutableStateOf(false) }
    LaunchedEffect(arrived, startsCovered, leaving) {
        if (leaving || !arrived || startsCovered == null) return@LaunchedEffect

        if (!openingCoverApplied) {
            if (startsCovered) fold.cover(true)
            openingCoverApplied = true
        }
        settled = true
        onSettled()
    }

    // A card being left stays composed while it fades out, and the next card's requests are for that
    // card's fold alone. Requests wait for the card to settle, so the fold never starts mid-flight.
    LaunchedEffect(session, fold, leaving) {
        if (leaving) return@LaunchedEffect
        session?.cardCoverRequests?.collect { request ->
            val handling = launch {
                try {
                    snapshotFlow { settled }.first { it }
                    request.reply.complete(fold.cover(request.covered))
                } finally {
                    request.reply.complete(CardCoverAnswer.NOT_PRESENTED)
                }
            }
            // A withdrawn request was answered NotPresented, so its card must not move after all.
            request.reply.invokeOnCompletion { cause -> if (cause != null) handling.cancel() }
        }
    }

    // Products draw their own loading state, so the host's spinner is only for one that is clearly late.
    val slowToOpen by produceState(initialValue = false, leaving) {
        value = false
        if (!leaving) {
            delay(PRODUCT_PROGRESS_DELAY)
            value = true
        }
    }

    Box(modifier = Modifier.fillMaxSize()) {
        ExpandedProductContent(
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer {
                    translationY = closeDrag.offsetPx
                    alpha = 1f - closeDrag.progress
                },
            session = session,
            showLoading = slowToOpen,
            overlayTop = { fold.shownPx },
            overlaySettled = { fold.settled && closeDrag.offsetPx == 0f },
        )

        FoldableCard(
            fold = fold,
            closeDrag = closeDrag,
            onClose = onBack
        ) {
            VerticalSpacer { mediumIncreased }

            ProductPocketCard(
                modifier = Modifier
                    .padding(horizontal = PolkadotTheme.spacings.mediumIncreased)
                    .pocketCardSharedElement(cardIndex),
                card = card,
                bindings = bindings,
                onOpen = null,
                onRemoveRequested = null
            )

            VerticalSpacer { mediumIncreased }
        }
    }
}

/**
 * The card above the product, draggable out of the way, or down past its unfolded rest to close it.
 *
 * The drag lives here rather than on the product, because the product is a WebView and forwards no
 * scrolling to Compose.
 */
@Composable
private fun FoldableCard(
    fold: ExpandedCardFoldState,
    closeDrag: CardCloseDragState,
    onClose: () -> Unit,
    content: @Composable () -> Unit,
) {
    Column(
        modifier = Modifier
            .windowInsetsPadding(WindowInsets.statusBars.only(WindowInsetsSides.Top))
            .fillMaxWidth()
            .offset { IntOffset(0, closeDrag.offsetPx.roundToInt()) }
            .clipToBounds()
            .layout { measurable, constraints ->
                val placeable = measurable.measure(constraints)
                fold.maxFoldPx = placeable.height.toFloat()
                val shown = (placeable.height - fold.foldedPx).roundToInt().coerceAtLeast(0)

                layout(placeable.width, shown) {
                    placeable.place(0, -fold.foldedPx.roundToInt())
                }
            }
            .draggable(
                orientation = Orientation.Vertical,
                state = rememberDraggableState { delta ->
                    val closing = closeDrag.offsetPx > 0f || (delta > 0f && fold.foldedPx == 0f)
                    if (closing) closeDrag.drag(delta) else fold.drag(delta)
                },
                onDragStarted = {
                    fold.beginDrag()
                    closeDrag.beginDrag()
                },
                onDragStopped = {
                    fold.endDrag()
                    closeDrag.release(onClose)
                },
            ),
        content = { content() },
    )
}

@Composable
private fun ExpandedProductContent(
    modifier: Modifier = Modifier,
    session: SpaHostSession?,
    showLoading: Boolean,
    overlayTop: () -> Int,
    overlaySettled: () -> Boolean,
) {
    // Stand-ins for a product that has not been asked for yet, so the card still has ground under it
    // on its way up. Remembered unconditionally: a composable cannot remember only sometimes.
    val noProgressYet = remember { MutableStateFlow<DotNsLoadProgress>(DotNsLoadProgress.Idle) }
    val noWebViewYet = remember { MutableStateFlow<WebView?>(null) }

    val loadProgress by (session?.loadProgress ?: noProgressYet).collectAsStateWithLifecycle()
    val webView by (session?.webView ?: noWebViewYet).collectAsStateWithLifecycle()

    // Once the product has painted it owns the space, so its own navigations and closing never bring the spinner back.
    var productShowing by remember { mutableStateOf(session?.loadProgress?.value == DotNsLoadProgress.Completed) }
    LaunchedEffect(loadProgress) {
        if (loadProgress == DotNsLoadProgress.Completed) productShowing = true
    }

    val settledOverlayTop by remember(overlayTop, overlaySettled) {
        derivedStateOf { if (overlaySettled()) overlayTop() else null }
    }
    val safeArea = rememberProductSafeArea(
        overlayTop = settledOverlayTop ?: 0,
        overlaySettled = settledOverlayTop != null,
    )
    val density = LocalDensity.current
    val uncovered = remember(safeArea, density) {
        with(density) { PaddingValues(top = safeArea.top.toDp(), bottom = safeArea.bottom.toDp()) }
    }

    // The app's own ground under the card until the product has something to show, so a page that
    // paints white does not flash through the arrival.
    Box(modifier = modifier.background(PolkadotTheme.colors.bg.surface.main)) {
        if (productShowing) {
            ProductWebViewHost(modifier = Modifier.fillMaxSize(), webView = webView, safeArea = safeArea)
        } else {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(uncovered),
                contentAlignment = Alignment.Center,
            ) {
                when {
                    loadProgress is DotNsLoadProgress.Failed -> NovaText(
                        text = stringResource(RCommon.string.product_resolution_error_unknown),
                        style = PolkadotTheme.typography.body.medium,
                        color = PolkadotTheme.colors.fg.secondary
                    )

                    showLoading -> ProductLoadProgress(progress = loadProgress)
                }
            }
        }
    }
}

/**
 * A product can take seconds to fetch on its first open, and the space below the card is empty for
 * all of it. Idle counts as loading here: the card is open, so the product is coming, and dotNS
 * reports nothing until its own lookup returns.
 */
@Composable
private fun ProductLoadProgress(progress: DotNsLoadProgress) {
    val downloaded = (progress as? DotNsLoadProgress.Downloading)?.fraction
    val indicator = Modifier.size(PRODUCT_PROGRESS_SIZE).testTag(PocketTestTags.PRODUCT_LOADING)
    if (downloaded == null) {
        NovaCircularProgressIndicator(modifier = indicator)
    } else {
        NovaCircularProgressIndicator(modifier = indicator, progress = { downloaded })
    }
}

private val PRODUCT_PROGRESS_SIZE = 48.dp
internal val PRODUCT_PROGRESS_DELAY = 1500.milliseconds
