package io.paritytech.polkadotapp.app.root.presentation.root

import android.content.Intent
import android.content.res.Resources
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.annotation.StyleRes
import androidx.appcompat.app.AppCompatActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.Density
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import androidx.navigation.NavController
import androidx.navigation.fragment.DialogFragmentNavigator
import androidx.navigation.fragment.NavHostFragment
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.app.BuildConfig
import io.paritytech.polkadotapp.app.R
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import io.paritytech.polkadotapp.app.root.presentation.debug.reportIssue.DebugScreenshotObserver
import io.paritytech.polkadotapp.app.root.presentation.root.compose.DevResetOverlay
import io.paritytech.polkadotapp.app.root.presentation.root.compose.IdBar
import io.paritytech.polkadotapp.app.root.presentation.root.compose.PaymentsSetupNotice
import io.paritytech.polkadotapp.app.root.presentation.root.compose.RootNavBarHost
import io.paritytech.polkadotapp.app.root.presentation.root.compose.StatusBarRow
import io.paritytech.polkadotapp.app.root.presentation.root.compose.chatoverlay.ChatExtensionOverlayHost
import io.paritytech.polkadotapp.common.presentation.deeplink.DeeplinkProcessingOutcome
import io.paritytech.polkadotapp.common.presentation.formatters.time.LocalTimeFormatter
import io.paritytech.polkadotapp.common.presentation.formatters.time.TimeFormatter
import io.paritytech.polkadotapp.common.presentation.notification.AppNotificationHost
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.common.presentation.notification.error
import io.paritytech.polkadotapp.common.presentation.paymentAsset.LocalPaymentAssetBrand
import io.paritytech.polkadotapp.common.presentation.paymentAsset.PaymentAssetBrandProvider
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.common.presentation.screens.ObserveViewModelEvents
import io.paritytech.polkadotapp.common.presentation.statusBar.StatusBarScrollHolder
import io.paritytech.polkadotapp.common.presentation.statusBar.StatusBarTitleHolder
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.common.utils.browseUrl
import io.paritytech.polkadotapp.common.utils.isEnabled
import io.paritytech.polkadotapp.common.utils.observe
import io.paritytech.polkadotapp.common.utils.observeWhenCreated
import io.paritytech.polkadotapp.design.components.docklet.DockletGestures
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.designsystem.themes.PolkadotAppTheme
import io.paritytech.polkadotapp.feature_app_update_api.domain.GooglePlayUpdater
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdateMethod
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdatePrompt
import io.paritytech.polkadotapp.feature_app_update_impl.presentation.recommended.RecommendedUpdateCopy
import io.paritytech.polkadotapp.feature_app_update_impl.presentation.recommended.RecommendedUpdateOverlay
import io.paritytech.polkadotapp.feature_app_update_impl.presentation.required.AppUpdateRequiredActivity
import io.paritytech.polkadotapp.feature_chats_impl.share.MediaShareReader
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.ChainHealthBarDefaults
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.ChainHealthIndicatorsWithTooltip
import io.paritytech.polkadotapp.feature_products_api.domain.funding.HostFunding
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import javax.inject.Inject
import kotlin.math.roundToInt
import io.paritytech.polkadotapp.common.R as RCommon

@AndroidEntryPoint
class RootActivity : AppCompatActivity(R.layout.activity_root) {
    @Inject
    lateinit var navigationHolder: NavigationHolder

    @Inject
    lateinit var contextManager: ContextManager

    @Inject
    lateinit var timeFormatter: TimeFormatter

    @Inject
    lateinit var appNotifier: AppNotifier

    @Inject
    lateinit var paymentAssetBrandProvider: PaymentAssetBrandProvider

    @Inject
    lateinit var mediaShareReader: MediaShareReader

    @Inject
    lateinit var router: RootRouter

    @Inject
    lateinit var statusBarScrollHolder: StatusBarScrollHolder

    @Inject
    lateinit var statusBarTitleHolder: StatusBarTitleHolder

    @Inject
    lateinit var hostFunding: HostFunding

    @Inject
    lateinit var googlePlayUpdater: GooglePlayUpdater

    private val googlePlayUpdateDownloaded = MutableStateFlow(false)

    private val viewModel by viewModels<RootViewModel>()

    private val dockletInputEvents = DockletInputEvents()

    private val dockletAutoHideTouchGate by lazy(LazyThreadSafetyMode.NONE) {
        DockletAutoHideTouchGate(ViewConfiguration.get(this).scaledTouchSlop.toFloat())
    }

    private val dockletStripTouches by lazy(LazyThreadSafetyMode.NONE) {
        val pullSlop = with(Density(this)) { DockletGestures.StripPullSlop.toPx() }
        DockletStripTouches(DockletStripTouchGate(pullSlop, DockletGestures.StripTapTimeout))
    }

    private val navHostFragment: NavHostFragment by lazy(LazyThreadSafetyMode.NONE) {
        supportFragmentManager.findFragmentById(R.id.rootNavHost) as NavHostFragment
    }

    private val navController: NavController by lazy(LazyThreadSafetyMode.NONE) {
        navHostFragment.navController
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT)
        )

        super.onCreate(savedInstanceState)

        navigationHolder.attach(navController)
        contextManager.attachActivity(this)
        lifecycleScope.launch { repeatOnLifecycle(Lifecycle.State.STARTED) { hostFunding.presentScreens() } }

        // Splash takes itself off the back stack, so a restored process never runs it again to report that it passed.
        if (savedInstanceState != null && navController.currentDestination?.id != R.id.splashFragment) {
            viewModel.onRestoredPastSplash()
        }

        intent?.let { processIntent(it, isRestored = savedInstanceState != null) }

        handleDeeplinkOutcome()
        syncSplashScreenTheme()
        if (BuildConfig.DEBUG) {
            setupDevResetOverlay()
        }
        if (FeatureOption.DEBUG_MENU.isEnabled && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            lifecycle.addObserver(DebugScreenshotObserver(this, navController, router, appNotifier))
        }
        setupRootNavBar()
        setupAppNotificationOverlay()

        setupChatExtensionOverlay()
        setupPaymentsSetupNotice()
        setupChainHealthBar()
        setupAppUpdatePrompts()
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        val touch = when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                dockletAutoHideTouchGate.onDown(DockletInput.Touch(ev.x, ev.y), onBackGestureEdge = isOnBackGestureEdge(ev.x))
                null
            }
            MotionEvent.ACTION_MOVE -> dockletAutoHideTouchGate.onMove(ev.x, ev.y)
            MotionEvent.ACTION_UP -> dockletAutoHideTouchGate.onUp()
            MotionEvent.ACTION_CANCEL -> {
                dockletAutoHideTouchGate.onCancel()
                null
            }
            else -> null
        }
        touch?.let(dockletInputEvents::report)
        return dockletStripTouches.dispatch(ev) { super.dispatchTouchEvent(it) }
    }

    private fun isOnBackGestureEdge(x: Float): Boolean {
        val decorView = window.decorView
        val edges = ViewCompat.getRootWindowInsets(decorView)?.getInsets(WindowInsetsCompat.Type.systemGestures()) ?: return false
        return x < edges.left || x >= decorView.width - edges.right
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN && event.keyCode != KeyEvent.KEYCODE_BACK) dockletInputEvents.report(DockletInput.Key)
        return super.dispatchKeyEvent(event)
    }

    override fun dispatchGenericMotionEvent(ev: MotionEvent): Boolean {
        if (ev.actionMasked == MotionEvent.ACTION_SCROLL) dockletInputEvents.report(DockletInput.Wheel)
        return super.dispatchGenericMotionEvent(ev)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)

        processIntent(intent, isRestored = false)
    }

    override fun onDestroy() {
        super.onDestroy()

        contextManager.detachActivity()
        navigationHolder.detach()
    }

    private fun syncSplashScreenTheme() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return

        viewModel.appTheme.observeWhenCreated { theme ->
            splashScreen.setSplashScreenTheme(theme.splashScreenTheme)
        }
    }

    private fun handleDeeplinkOutcome() {
        viewModel.showDeeplinkOutcome.observe { deeplinkProcessingOutcome ->
            when (deeplinkProcessingOutcome) {
                DeeplinkProcessingOutcome.NoOp -> {}

                is DeeplinkProcessingOutcome.ShowMessage -> appNotifier.error(
                    deeplinkProcessingOutcome.message
                )

                is DeeplinkProcessingOutcome.Navigate -> deeplinkProcessingOutcome.navigate()
            }
        }
    }

    private fun setupDevResetOverlay() {
        val composeView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                val showPrompt by viewModel.showDevResetPrompt.collectAsStateWithLifecycle()
                DevResetOverlay(
                    isVisible = showPrompt,
                    onStartOverClick = viewModel::onDevResetStartOverClick,
                    onDismissClick = viewModel::onDevResetDismissClick,
                )
            }
        }
        addContentView(composeView, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    private fun setupAppUpdatePrompts() {
        viewModel.appUpdatePrompt.observe { prompt ->
            if (prompt is AppUpdatePrompt.Required) {
                startActivity(AppUpdateRequiredActivity.newIntent(this))
            }
            googlePlayUpdateDownloaded.value = prompt is AppUpdatePrompt.Recommended &&
                prompt.method is AppUpdateMethod.GooglePlay &&
                googlePlayUpdater.offerRecommendedUpdate(this)
        }

        val composeView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                val recommended = viewModel.appUpdatePrompt.collectAsStateWithLifecycle().value as? AppUpdatePrompt.Recommended
                val downloaded by googlePlayUpdateDownloaded.collectAsStateWithLifecycle()
                RecommendedUpdateOverlay(
                    isVisible = recommended?.method is AppUpdateMethod.Link || downloaded,
                    copy = recommended?.method?.let(RecommendedUpdateCopy::of),
                    onUpdateClick = recommended?.method?.let(::recommendedUpdateAction),
                    onLaterClick = viewModel::onAppUpdateLaterClick,
                )
            }
        }
        addContentView(composeView, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    private fun recommendedUpdateAction(method: AppUpdateMethod): (() -> Unit)? = when (method) {
        AppUpdateMethod.GooglePlay -> googlePlayUpdater::installDownloadedUpdate
        is AppUpdateMethod.Link -> method.url?.let { url -> { browseUrl(url) } }
    }

    private fun setupAppNotificationOverlay() {
        val composeView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                val paymentAssetBrand by paymentAssetBrandProvider.brand.collectAsStateWithLifecycle()

                CompositionLocalProvider(LocalPaymentAssetBrand provides paymentAssetBrand) {
                    PolkadotTheme {
                        ObserveViewModelEvents(viewModel, appNotifier)

                        AppNotificationHost(modifier = Modifier.fillMaxSize(), notifier = appNotifier)
                    }
                }
            }
        }
        addContentView(composeView, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    private fun setupChainHealthBar() {
        val navHost = findViewById<View>(R.id.rootNavHost)

        findViewById<ComposeView>(R.id.connectionStatusBanner).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                val model by viewModel.chainsHealth.collectAsStateWithLifecycle()
                val tooltipVisible by viewModel.isNetworkStatusTooltipVisible.collectAsStateWithLifecycle()
                val currentTab by viewModel.currentTab.collectAsStateWithLifecycle()
                val currentEntry by navController.currentBackStackEntryFlow.collectAsStateWithLifecycle(initialValue = null)
                val scroll = statusBarScrollHolder.state
                val titleShown = statusBarTitleHolder.isShown && currentEntry?.destination !is DialogFragmentNavigator.Destination

                LaunchedEffect(currentEntry?.id, currentTab) { statusBarScrollHolder.reset() }

                PolkadotTheme {
                    IdBar(
                        scroll = scroll,
                        backdropSource = navHost,
                        showsScrim = titleShown,
                        pinned = tooltipVisible,
                    ) {
                        StatusBarRow(
                            title = { if (titleShown) statusBarTitleHolder.Title() },
                            indicators = {
                                ChainHealthIndicatorsWithTooltip(
                                    model = model,
                                    tooltipVisible = tooltipVisible,
                                    onTooltipDismiss = viewModel::dismissNetworkStatusTooltip,
                                )
                            },
                        )
                    }
                }
            }
        }

        val barHeightPx = (ChainHealthBarDefaults.ContentHeight.value * resources.displayMetrics.density).roundToInt()

        // Keyboard animation frames reach the subtree through this callback and never through the apply
        // listener below, so both have to inflate or the content jumps while the IME slides in.
        ViewCompat.setWindowInsetsAnimationCallback(
            navHost,
            object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onProgress(
                    insets: WindowInsetsCompat,
                    runningAnimations: MutableList<WindowInsetsAnimationCompat>,
                ): WindowInsetsCompat = insets.inflateTopInsets(barHeightPx)
            },
        )

        ViewCompat.setOnApplyWindowInsetsListener(navHost) { _, insets ->
            insets.inflateTopInsets(barHeightPx)
        }
    }

    // Only the status-bar top: systemBars picks this up via its union, while setting the compound type
    // here would clobber navigationBars.top and push the chat input row upward.
    private fun WindowInsetsCompat.inflateTopInsets(extraTopPx: Int): WindowInsetsCompat {
        val statusBars = getInsets(WindowInsetsCompat.Type.statusBars())
        return WindowInsetsCompat.Builder(this)
            .setInsets(
                WindowInsetsCompat.Type.statusBars(),
                Insets.of(statusBars.left, statusBars.top + extraTopPx, statusBars.right, statusBars.bottom),
            )
            .build()
    }

    private fun setupRootNavBar() {
        val navHost = findViewById<View>(R.id.rootNavHost)
        val composeView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                val chainsHealth by viewModel.chainsHealth.collectAsStateWithLifecycle()
                PolkadotTheme {
                    Box(modifier = Modifier.fillMaxSize().semantics { testTagsAsResourceId = true }) {
                        RootNavBarHost(
                            navController = navController,
                            chainsHealth = chainsHealth,
                            dockletInputs = dockletInputEvents.events,
                            backdropSource = navHost,
                            onDockletCatchStrip = { dockletStripTouches.catchStrip = it },
                        )
                    }
                }
            }
        }
        addContentView(composeView, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    private fun setupChatExtensionOverlay() {
        val composeView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                CompositionLocalProvider(LocalTimeFormatter provides timeFormatter) {
                    ChatExtensionOverlayHost(
                        navController = navController,
                        overlays = viewModel.chatOverlays,
                        isOnboarded = viewModel.isOnboarded,
                        bottomNavHeight = viewModel.bottomNavHeight,
                    )
                }
            }
        }
        addContentView(composeView, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    private fun setupPaymentsSetupNotice() {
        val composeView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                val isVisible by viewModel.isPaymentsSetupNoticeVisible.collectAsStateWithLifecycle()
                PaymentsSetupNotice(
                    modifier = Modifier.fillMaxSize(),
                    isVisible = isVisible,
                    onDismissClick = viewModel::dismissPaymentsSetupNotice,
                )
            }
        }
        addContentView(composeView, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    private fun processIntent(intent: Intent, isRestored: Boolean) {
        if (mediaShareReader.canRead(intent)) {
            val isReplayed = isRestored || (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0
            if (!isReplayed) viewModel.handleMediaShare(mediaShareReader.read(intent))
            return
        }

        intent.data?.let {
            viewModel.handleDeepLink(it)
        }
    }
}

@get:StyleRes
private val PolkadotAppTheme.splashScreenTheme: Int
    get() = when (this) {
        PolkadotAppTheme.BerlinNight -> Resources.ID_NULL
        PolkadotAppTheme.BerlinDay -> RCommon.style.Theme_PolkadotApp_Splash_BerlinDay
        PolkadotAppTheme.Lisbon -> RCommon.style.Theme_PolkadotApp_Splash_Lisbon
        PolkadotAppTheme.Malta -> RCommon.style.Theme_PolkadotApp_Splash_Malta
        PolkadotAppTheme.Tokyo -> RCommon.style.Theme_PolkadotApp_Splash_Tokyo
    }
