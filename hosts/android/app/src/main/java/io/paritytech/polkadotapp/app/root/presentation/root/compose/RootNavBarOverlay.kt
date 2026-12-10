package io.paritytech.polkadotapp.app.root.presentation.root.compose

import android.app.Activity
import android.os.Build
import android.view.View
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.annotation.RequiresApi
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.tappableElement
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.app.root.domain.main.DockletTip
import io.paritytech.polkadotapp.app.root.presentation.root.DockletCatchStrip
import io.paritytech.polkadotapp.app.root.presentation.root.DockletInput
import io.paritytech.polkadotapp.common.presentation.tabbar.DockletSlotAction
import io.paritytech.polkadotapp.common.presentation.tabbar.TabBarBaseInset
import io.paritytech.polkadotapp.common.presentation.tabbar.TabBarMode
import io.paritytech.polkadotapp.common.presentation.tabbar.dockletSlotTap
import io.paritytech.polkadotapp.common.presentation.tabs.BottomTab
import io.paritytech.polkadotapp.design.components.docklet.DockletDrawbridge
import io.paritytech.polkadotapp.design.components.docklet.DockletFrame
import io.paritytech.polkadotapp.design.components.docklet.DockletGeometry
import io.paritytech.polkadotapp.design.components.docklet.DockletLanding
import io.paritytech.polkadotapp.design.components.docklet.DockletMaterials
import io.paritytech.polkadotapp.design.components.docklet.DockletStep
import io.paritytech.polkadotapp.design.components.docklet.dockletBackdrop
import io.paritytech.polkadotapp.design.components.docklet.rememberDockletBackdrop
import io.paritytech.polkadotapp.design.components.docklet.rememberDockletCardState
import io.paritytech.polkadotapp.design.components.docklet.rememberDockletGlowMasks
import io.paritytech.polkadotapp.design.components.docklet.rememberDockletHideState
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.design.utils.collectAsEffect
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicatorsModel
import io.paritytech.polkadotapp.feature_products_api.domain.browser.TabInfo
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.ImmutableMap
import kotlinx.collections.immutable.persistentListOf
import kotlinx.coroutines.flow.Flow
import kotlin.math.abs

private val NUB_WIDTH = TabBarBaseInset

// On press the bar pops out this far so its edge sits under the finger, ready to be dragged (a plain
// tap without a drag still opens it fully).
private val PRESS_PEEK = 48.dp

// Extra grab band above the pill so the bar is easy to catch even off its visible edge.
internal val SWIPE_AREA_EXPANSION = 32.dp

// Horizontal fling faster than this (dp per second) settles the bar in the fling direction regardless of
// how far it was dragged. Matches Material's swipeable velocity threshold.
private val FLING_VELOCITY_THRESHOLD = 125.dp

private const val BEHIND_CARD_DIM = 1f - DockletMaterials.BehindCardBrightness

/**
 * Hosts the global navigation bar as a right-edge pull-out. The bar sits off-screen with only a [NUB_WIDTH]
 * nub showing; dragging it left reveals it, and it springs into place on release. Tapping outside collapses
 * it. Its current intrusion (dp) is reported via [onOffset] so screens can shift aside. Unless [barMode] shows
 * the bar it is not shown at all. On each screen entry ([screenKey] changes) the bar snaps back to its default posture.
 */
@Composable
fun RootNavBarOverlay(
    barMode: TabBarMode,
    screenKey: String?,
    currentTab: BottomTab,
    tabWarnings: ImmutableMap<BottomTab, Boolean>,
    openApps: ImmutableList<TabInfo>,
    chainsHealth: ChainHealthIndicatorsModel,
    scannerTooltipVisible: Boolean,
    openScanPanelRequests: Flow<Unit>,
    dockletTip: DockletTip?,
    dockletAutoHideEnabled: Boolean,
    dockletInputs: Flow<DockletInput>,
    backdropSource: View?,
    onDockletCatchStrip: (DockletCatchStrip?) -> Unit,
    onTabSelected: (BottomTab) -> Unit,
    onScannerTooltipDismiss: () -> Unit,
    onDockletHidden: (DockletTip) -> Unit,
    takeSessionPeek: () -> Boolean,
    onDockletTipDismiss: () -> Unit,
    onAppClick: (Long) -> Unit,
    onAppClose: (Long) -> Unit,
    onOffset: (Dp) -> Unit,
    onBarHeight: (Dp) -> Unit,
    onBarHiddenFraction: (Float) -> Unit,
) {
    val navigationInset = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    val threeButtonNavigation = WindowInsets.tappableElement.asPaddingValues().calculateBottomPadding() > 0.dp
    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        val dock = DockletGeometry.dockFrame(maxWidth, maxHeight, navigationInset, threeButtonNavigation)
        val drawbridge = remember(dock, maxWidth, maxHeight) { DockletDrawbridge(dock, maxWidth, maxHeight) }
        val scope = rememberCoroutineScope()
        val density = LocalDensity.current
        val ime = WindowInsets.ime
        val keyboardUp by remember(ime, density) { derivedStateOf { ime.getBottom(density) > 0 } }
        val nubPx = with(density) { NUB_WIDTH.toPx() }
        val flingVelocityPx = with(density) { FLING_VELOCITY_THRESHOLD.toPx() }
        val pull = remember(scope, nubPx, flingVelocityPx) { TabBarPullState(scope, nubPx, flingVelocityPx) }
        val cardState = rememberDockletCardState()
        val backdrop = rememberDockletBackdrop(backdropSource)
        val focusManager = LocalFocusManager.current
        var keyboardRequested by remember { mutableStateOf(false) }
        val barShown = barMode.showsBar

        // A screen never inherits the previous one's pulled-out position.
        LaunchedEffect(pull.maxOffset, barShown, screenKey) {
            pull.snapToDefault(barShown)
        }
        // Report the bar's visible width off snapshots, so the per-frame drag doesn't recompose the overlay.
        LaunchedEffect(Unit) {
            snapshotFlow { pull.visibleWidthPx }.collect { onOffset(with(density) { it.toDp() }) }
        }
        val restingHeight = maxHeight - dock.top + DockletGeometry.PillProud
        // A hidden bar reports no width and no height: ChatExtensionOverlayHost reads a non-zero height as a bar being there.
        LaunchedEffect(barShown) {
            if (!barShown) onOffset(0.dp)
        }
        LaunchedEffect(barShown, restingHeight) {
            onBarHeight(if (barShown) restingHeight else 0.dp)
        }

        val openCard: (DockletStep) -> Unit = { step ->
            onScannerTooltipDismiss()
            cardState.open(step)
            pull.openScan()
        }
        val changeCardStep: (DockletStep) -> Unit = { step ->
            cardState.changeStep(step)
            keyboardRequested = step == DockletStep.Step2
            if (step == DockletStep.Step1) focusManager.clearFocus()
        }
        val openSearch = {
            openCard(DockletStep.Step2)
            keyboardRequested = true
        }
        var searchAfterRestore by remember { mutableStateOf(false) }
        var dockletAreas by remember { mutableStateOf<ImmutableList<DockletFrame>>(persistentListOf()) }
        val hideState = rememberDockletHideState(drawbridge) { landing ->
            when (landing) {
                DockletLanding.HiddenBySwipe, DockletLanding.HiddenQuietly -> {
                    pull.collapsePanels()
                    onDockletHidden(if (landing == DockletLanding.HiddenQuietly) DockletTip.AutoHidden else DockletTip.Tucked)
                    if (barShown && takeSessionPeek()) peek()
                }
                DockletLanding.Shown -> {
                    onDockletTipDismiss()
                    if (searchAfterRestore) {
                        searchAfterRestore = false
                        openSearch()
                    }
                }
            }
        }

        LaunchedEffect(hideState) {
            snapshotFlow { hideState.hiddenFraction }.collect(onBarHiddenFraction)
        }

        val glowMasks = rememberDockletGlowMasks()
        val barVisibility = remember { MutableTransitionState(barShown) }
        barVisibility.targetState = barShown
        var previousBarMode by remember { mutableStateOf<TabBarMode?>(null) }
        LaunchedEffect(barMode) {
            val tucksOnArrival = barMode is TabBarMode.TuckedOverScreen ||
                (barMode is TabBarMode.TuckedOverScreenIfAutoHideOn && dockletAutoHideEnabled)
            if (tucksOnArrival) {
                val barWasShown = previousBarMode?.showsBar == true && barVisibility.isIdle && barVisibility.currentState
                if (barWasShown) hideState.slideTuck() else hideState.tuck()
            }
            previousBarMode = barMode
        }
        val barGone by remember { derivedStateOf { barVisibility.isIdle && !barVisibility.currentState } }
        LaunchedEffect(barMode, barGone) {
            if (barMode is TabBarMode.HiddenByScreen && barGone) hideState.untuck()
        }

        openScanPanelRequests.collectAsEffect { _, _ ->
            if (hideState.countsAsHidden) {
                searchAfterRestore = true
                hideState.restore()
            } else {
                openSearch()
            }
        }

        LaunchedEffect(pull.scanExpanded) {
            if (pull.scanExpanded) {
                cardState.open(DockletStep.Step1)
            } else {
                keyboardRequested = false
                focusManager.clearFocus()
                cardState.close()
            }
        }

        val cardOpen = barShown && pull.scanExpanded
        // Composed only while open, so it registers after the screens' own BackHandlers and runs before them.
        if (cardOpen) {
            val searchBack = {
                if (cardState.step == DockletStep.Step2) changeCardStep(DockletStep.Step1) else pull.collapsePanels()
            }
            BackHandler(onBack = searchBack)
            OverlayBackCallback(onBack = searchBack)
        }

        val scrimVisible by remember(barShown) {
            derivedStateOf { barShown && pull.panelExpanded }
        }

        val tooltipVisible by remember(barShown, scannerTooltipVisible) {
            derivedStateOf { barShown && scannerTooltipVisible && pull.isFullyOpen }
        }

        val shade = PolkadotTheme.colors.bg.surface.overlay
        Box(modifier = Modifier.fillMaxSize()) {
            if (barShown) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .dockletBackdrop(
                            backdrop = backdrop,
                            shape = RectangleShape,
                            sigma = { DockletMaterials.BehindCardBlurSigma * cardState.clampedProgress },
                        )
                        .drawBehind {
                            drawRect(shade.copy(alpha = BEHIND_CARD_DIM * cardState.clampedProgress))
                        },
                )
            }

            if (scrimVisible) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                        ) {
                            if (pull.panelExpanded) pull.collapsePanels() else pull.collapse()
                        },
                )
            }

            val edgeOffset: (Int) -> Int = { -it }
            AnimatedVisibility(
                visibleState = barVisibility,
                enter = slideInHorizontally(initialOffsetX = edgeOffset) + fadeIn(),
                exit = slideOutHorizontally(targetOffsetX = edgeOffset) + fadeOut(),
            ) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .graphicsLayer { translationX = -pull.offset },
                ) {
                    RootNavBar(
                        cardState = cardState,
                        backdrop = backdrop,
                        currentTab = currentTab,
                        tabWarnings = tabWarnings,
                        apps = openApps,
                        appsExpanded = pull.appsExpanded,
                        chainsHealth = chainsHealth,
                        networkStatusExpanded = pull.networkStatusExpanded,
                        scannerTooltipVisible = tooltipVisible,
                        keyboardRequested = keyboardRequested,
                        pullState = pull,
                        forceShown = barShown,
                        hideState = hideState,
                        dock = dock,
                        onDockletAreas = { dockletAreas = it },
                        onSlotClick = { target ->
                            when (val action = dockletSlotTap(target = target, currentTab = currentTab, onMain = barMode == TabBarMode.Main, cardOpen = pull.scanExpanded)) {
                                DockletSlotAction.CloseCard -> pull.collapsePanels()
                                DockletSlotAction.ToggleApps -> pull.toggleApps()
                                DockletSlotAction.ToggleNetworkStatus -> pull.toggleNetworkStatus()
                                // Selecting the tab you are already on adds no back-stack entry, so the
                                // panel would otherwise stay up with its tab deselected.
                                is DockletSlotAction.SelectTab -> {
                                    pull.collapsePanels()
                                    onTabSelected(action.tab)
                                }
                            }
                        },
                        onOpenCard = openCard,
                        onCloseCard = {
                            pull.collapsePanels()
                            cardState.close()
                        },
                        onCardStepChange = changeCardStep,
                        onKeyboardRequest = { keyboardRequested = true },
                        onAppClick = onAppClick,
                        onAppClose = onAppClose,
                        onScanHandled = { navigate -> pull.collapsePanels(); navigate?.invoke() },
                        onScannerTooltipDismiss = onScannerTooltipDismiss,
                        onBarWidthChange = pull::setBarWidth,
                    )
                }
            }

            if (barShown) {
                DockletAutoHideEffect(
                    hideState = hideState,
                    enabled = dockletAutoHideEnabled,
                    searchOpen = pull.scanExpanded,
                    keyboardUp = keyboardUp,
                    tipShown = (hideState.countsAsHidden && dockletTip != null) || tooltipVisible,
                    panelExpanded = pull.appsExpanded || pull.networkStatusExpanded,
                    dockletAreas = { dockletAreas },
                    inputs = dockletInputs,
                )
                if (hideState.countsAsHidden && !pull.scanExpanded) {
                    // A screen's own Back callback registers when it starts; re-registering on each tucked screen keeps this one on top.
                    key(barMode) {
                        HiddenDockBack(hideState = hideState, restoresOnBack = barMode == TabBarMode.Main)
                    }
                }
                if (!keyboardUp) {
                    HiddenDockGlow(
                        hideState = hideState,
                        glowMasks = glowMasks,
                        dockletTip = dockletTip,
                        onTipDismiss = onDockletTipDismiss,
                        onCatchStrip = onDockletCatchStrip,
                    )
                }
            }
        }
    }
}

// Outranks the keyboard's default-priority back callback, so one Back closes the card and the keyboard.
@Composable
private fun OverlayBackCallback(onBack: () -> Unit) {
    val activity = LocalActivity.current
    val currentOnBack by rememberUpdatedState(onBack)
    DisposableEffect(activity) {
        val unregister = if (activity != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            registerOverlayBack(activity) { currentOnBack() }
        } else {
            null
        }
        onDispose { unregister?.invoke() }
    }
}

@RequiresApi(Build.VERSION_CODES.BAKLAVA)
private fun registerOverlayBack(activity: Activity, onBack: () -> Unit): () -> Unit {
    val dispatcher = activity.onBackInvokedDispatcher
    val callback = OnBackInvokedCallback { onBack() }
    dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_OVERLAY, callback)
    return { dispatcher.unregisterOnBackInvokedCallback(callback) }
}

internal fun Modifier.pullOutGestures(pull: TabBarPullState, forceShown: Boolean, density: Density): Modifier =
    pointerInput(pull.maxOffset, forceShown) {
        if (forceShown || pull.maxOffset <= 0f) return@pointerInput
        val peekPx = with(density) { PRESS_PEEK.toPx() }
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val collapsed = pull.peek(peekPx)
            val pass = if (collapsed) PointerEventPass.Initial else PointerEventPass.Main
            if (collapsed) down.consume()
            val startX = down.position.x
            var dragging = false
            val velocityTracker = VelocityTracker()
            velocityTracker.addPointerInputChange(down)
            while (true) {
                val change = awaitPointerEvent(pass).changes.firstOrNull { it.id == down.id } ?: break
                if (!change.pressed) {
                    if (collapsed) change.consume()
                    break
                }
                velocityTracker.addPointerInputChange(change)
                if (!dragging && abs(change.position.x - startX) > viewConfiguration.touchSlop) {
                    dragging = true
                }
                if (dragging) {
                    // Dragging right (from the left nub) opens the bar.
                    pull.dragBy(-change.positionChange().x)
                    change.consume()
                } else if (collapsed) {
                    change.consume()
                }
            }
            when {
                dragging -> pull.settleAfterDrag(-velocityTracker.calculateVelocity().x)
                collapsed -> pull.openFromNub()
                else -> pull.undoPeek()
            }
        }
    }

internal fun Modifier.grabBandAbove(band: Dp): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minHeight = 0))
    val height = (placeable.height + band.roundToPx()).coerceIn(constraints.minHeight, constraints.maxHeight)

    layout(placeable.width, height) {
        placeable.place(0, height - placeable.height)
    }
}
