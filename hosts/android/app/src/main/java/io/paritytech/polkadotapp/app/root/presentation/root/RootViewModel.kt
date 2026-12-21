package io.paritytech.polkadotapp.app.root.presentation.root

import android.net.Uri
import androidx.lifecycle.viewModelScope
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.app.root.domain.RootInteractor
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.deeplink.DeepLinkHandler
import io.paritytech.polkadotapp.common.presentation.deeplink.DeeplinkProcessingOutcome
import io.paritytech.polkadotapp.common.presentation.deeplink.flatten
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.presentation.tabbar.BottomNavHeightProvider
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.common.utils.OneShotEventChannel
import io.paritytech.polkadotapp.common.utils.disable
import io.paritytech.polkadotapp.common.utils.enable
import io.paritytech.polkadotapp.common.utils.isEnabled
import io.paritytech.polkadotapp.common.utils.shareInBackground
import io.paritytech.polkadotapp.common.utils.stateInBackground
import io.paritytech.polkadotapp.design.theme.AppThemeSelector
import io.paritytech.polkadotapp.feature_app_update_api.domain.AppUpdatePromptService
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdatePrompt
import io.paritytech.polkadotapp.feature_chats_api.domain.chatRequest.ChatRequestServiceCoordinator
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatBotStateController
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatOverlay
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MediaShareError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.asMediaShareError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.toPresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.ShareToChatPayload
import io.paritytech.polkadotapp.feature_chats_impl.share.MediaShareHandler
import io.paritytech.polkadotapp.feature_coinage_api.domain.deposit.AutoConvertDepositService
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentWorkerStarter
import io.paritytech.polkadotapp.feature_coinage_api.domain.service.CoinageServiceStarter
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthMixin
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationState
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationStateProvider
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.runWhileThisInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestListener
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferRequestPayload
import io.paritytech.polkadotapp.feature_products_impl.domain.exploreProducts.ExploreProductsService
import io.paritytech.polkadotapp.feature_products_impl.presentation.workerCrash.WorkerCrashNotifier
import io.paritytech.polkadotapp.feature_settings_impl.domain.interactors.SyncPriceCurrencyChange
import io.paritytech.polkadotapp.feature_splash_api.presentation.SplashPassedObserver
import io.paritytech.polkadotapp.feature_sso_impl.domain.SsoService
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_usernames_api.domain.usecase.ObserveAccountOnboardingStatusUseCase
import io.paritytech.polkadotapp.tools_jwt_auth_impl.domain.warmUp.JwtAuthWarmUpService
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChangedBy
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import timber.log.Timber
import javax.inject.Inject

@HiltViewModel
class RootViewModel @Inject constructor(
    private val rootInteractor: RootInteractor,
    private val syncPriceCurrencyChange: SyncPriceCurrencyChange,
    private val deeplinkHandler: DeepLinkHandler,
    private val splashPassedObserver: SplashPassedObserver,
    private val remoteConfigService: RemoteConfigService,
    private val depositService: AutoConvertDepositService,
    private val coinageServiceStarter: CoinageServiceStarter,
    private val externalPaymentWorkerStarter: ExternalPaymentWorkerStarter,
    private val statementStoreSlotAllocator: StatementStoreSlotAllocator,
    private val ssoService: SsoService,
    private val chatRequestServiceCoordinator: ChatRequestServiceCoordinator,
    private val exploreProductsService: ExploreProductsService,
    private val jwtAuthWarmUpService: JwtAuthWarmUpService,
    private val activeInstallationStateProvider: ActiveInstallationStateProvider,
    private val deviceTransferRequestListener: DeviceTransferRequestListener,
    private val rootRouter: RootRouter,
    private val chatBotStateController: ChatBotStateController,
    private val mediaShareHandler: MediaShareHandler,
    private val workerCrashNotifier: WorkerCrashNotifier,
    private val appUpdatePromptService: AppUpdatePromptService,
    navigationHolder: NavigationHolder,
    appThemeSelector: AppThemeSelector,
    chatEngine: ChatEngine,
    featureOverlays: Set<@JvmSuppressWildcards ChatOverlay>,
    observeAccountOnboardingStatus: ObserveAccountOnboardingStatusUseCase,
    bottomNavHeightProvider: BottomNavHeightProvider,
    chainHealthMixinFactory: ChainHealthMixin.Factory,
    coroutineDispatchers: CoroutineDispatchers,
) : BaseViewModel(), RootContract {
    // Prepended: each overlay gets its own padded box, so appending would push the extension overlays up.
    override val chatOverlays = chatEngine.observeActiveOverlays().map { featureOverlays.toList() + it }
    override val isOnboarded = observeAccountOnboardingStatus().map { it.isOnboarded }
    override val bottomNavHeight = bottomNavHeightProvider.heightDp
    val appTheme = appThemeSelector.selectedTheme
    override val chainsHealth = chainHealthMixinFactory.create(this).model
    override val currentTab = navigationHolder.currentTab

    private val networkStatusTooltipDismissed = MutableStateFlow(!rootInteractor.shouldShowNetworkStatusTooltip())
    private val chainRingsOnScreen = chainsHealth.map { it.rows.isNotEmpty() }

    override val isNetworkStatusTooltipVisible = combine(
        networkStatusTooltipDismissed,
        isOnboarded,
        chainRingsOnScreen,
    ) { dismissed, onboarded, ringsOnScreen ->
        !dismissed && onboarded && ringsOnScreen
    }.stateInBackground(initialValue = false)

    private val paymentsSetupNoticeDismissed = MutableStateFlow(false)

    // Registration starts only after onboarding, so a wait before it is not a delayed backup.
    override val isPaymentsSetupNoticeVisible = combine(
        rootInteractor.observePaymentsSetupPending(),
        isOnboarded,
        paymentsSetupNoticeDismissed,
    ) { pending, onboarded, dismissed ->
        pending && onboarded && !dismissed
    }.stateInBackground(initialValue = false)

    override val appUpdatePrompt = appUpdatePromptService.observe()
        .stateInBackground(initialValue = AppUpdatePrompt.None)

    private val servicesScope = ComputationalScope(viewModelScope + coroutineDispatchers.computation)

    init {
        with(servicesScope) {
            launch {
                activeInstallationStateProvider.runWhileThisInstallation { startActiveInstallationServices() }
            }

            launch {
                remoteConfigService.sync()
                    .onSuccess { launchServicesBasedOnRemoteConfig() }
            }

            launch { jwtAuthWarmUpService.warmUpToken() }
            launch { rootInteractor.printAccountAddresses() }
            launch { checkDevReset() }
            launch { workerCrashNotifier.showNotices() }
        }
        watchSsoEvents(servicesScope)
        launch { leaveWhenThisPhoneIsReplaced() }
        launch { openTransferRequests() }
    }

    private suspend fun leaveWhenThisPhoneIsReplaced() {
        var wasActive = false
        activeInstallationStateProvider.observeState().collect { state ->
            if (wasActive && state == ActiveInstallationState.NOT_THIS_INSTALLATION) rootRouter.openDeviceTransferReceiver()
            wasActive = state == ActiveInstallationState.THIS_INSTALLATION ||
                state == ActiveInstallationState.HANDING_OVER_TO_ANOTHER_INSTALLATION
        }
    }

    private suspend fun openTransferRequests() {
        combine(isOnboarded, deviceTransferRequestListener.observePendingRequest()) { isOnboarded, request ->
            request?.takeIf { isOnboarded }
        }
            .distinctUntilChangedBy { it?.requestId }
            .filterNotNull()
            .collect { request ->
                rootRouter.openDeviceTransferRequest(
                    DeviceTransferRequestPayload(
                        requestId = request.requestId,
                        deviceModel = request.deviceModel,
                        operatingSystem = request.operatingSystem,
                        createdAt = request.createdAt,
                    ),
                )
            }
    }

    private fun CoroutineScope.startActiveInstallationServices() {
        with(ComputationalScope(this)) {
            // Durability must not hang off the remote config fetch: a failed sync would otherwise skip
            // handoff release and transaction recovery for the whole session.
            coinageServiceStarter.start()
            externalPaymentWorkerStarter.start()

            launch { chatRequestServiceCoordinator.runChatRequestServices() }
            launch { chatBotStateController.applyDefaultBotStates() }
        }
    }

    private fun launchServicesBasedOnRemoteConfig() {
        with(servicesScope) {
            launch { rootInteractor.syncPrices() }
            launch {
                activeInstallationStateProvider.runWhileThisInstallation {
                    with(ComputationalScope(this)) { depositService.startObserveAndConvert() }
                    statementStoreSlotAllocator.scheduleSlotRenewals()
                }
            }
            launch { syncPriceCurrencyChange.startObserving() }

            rootInteractor.startUpdateSystems().shareInBackground()
        }
        warmUpWebProducts(servicesScope)
    }

    private fun warmUpWebProducts(scope: ComputationalScope) {
        if (FeatureOption.BROWSE_TAB.isEnabled) {
            scope.launch { exploreProductsService.warmUpExploreLoading() }
        }
    }

    override val showDevResetPrompt = MutableStateFlow(false)

    override fun onDevResetStartOverClick() {
        launch { rootInteractor.clearAllAndClose() }
    }

    override fun onDevResetDismissClick() {
        showDevResetPrompt.disable()
    }

    override fun dismissNetworkStatusTooltip() {
        if (networkStatusTooltipDismissed.value) return
        networkStatusTooltipDismissed.value = true
        rootInteractor.markNetworkStatusTooltipShown()
    }

    override fun dismissPaymentsSetupNotice() {
        paymentsSetupNoticeDismissed.value = true
    }

    override fun onAppUpdateLaterClick() {
        val prompt = appUpdatePrompt.value
        if (prompt is AppUpdatePrompt.Recommended) {
            appUpdatePromptService.dismissRecommended(prompt.latestBuild)
        }
    }

    private suspend fun checkDevReset() {
        if (rootInteractor.isDevResetNeeded()) {
            showDevResetPrompt.enable()
        }
    }

    private val _showDeeplinkOutcome = OneShotEventChannel<DeeplinkProcessingOutcome>()
    val showDeeplinkOutcome = _showDeeplinkOutcome.receiveAsFlow()

    fun onRestoredPastSplash() {
        splashPassedObserver.setSplashPassed()
    }

    fun handleDeepLink(uri: Uri) = launch {
        splashPassedObserver.awaitSplashPassed()
        val outcome = deeplinkHandler.handle(uri)
            .onFailure { Timber.e(it, "Failed to handle deeplink") }
            .flatten()
        _showDeeplinkOutcome.trySend(outcome)
    }

    fun handleMediaShare(payload: ShareToChatPayload) = launch {
        splashPassedObserver.awaitSplashPassed()

        val result = if (isOnboarded.first()) {
            mediaShareHandler.handle(payload)
        } else {
            Result.failure(MediaShareError.NoAccount)
        }

        result.onFailure { showPresentationError(it.asMediaShareError().toPresentationError()) }
    }

    private fun watchSsoEvents(scope: CoroutineScope) {
        if (FeatureOption.LINKED_DEVICES.isEnabled) {
            ssoService.watchSsoEvents().launchIn(scope)
        }
    }
}
