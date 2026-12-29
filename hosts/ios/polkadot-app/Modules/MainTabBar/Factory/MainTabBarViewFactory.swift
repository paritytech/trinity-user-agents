import UIKit
import Keystore_iOS
import Operation_iOS
import UIKitExt
import Products

enum MainTabBarViewFactory {
    @MainActor
    static func createView(
        dependencies: MainTabBarDependencies,
        observer: RootStateObserving,
        windowScene: UIWindowScene?
    ) -> MainTabBarViewProtocol? {
        let userNotificationService = dependencies.userNotificationService
        let foregroundVisibilityReporter = dependencies.foregroundVisibilityReporter
        let deepLinkHandling = dependencies.deepLinkHandling
        let flowStateProvider = dependencies.flowStateProvider
        let spaFlowState = flowStateProvider.flowState()

        // Taking the lease starts the services; the interactor releases it.
        guard let servicesLease = DashboardServices.manager.acquireInteractive() else {
            return nil
        }

        let serviceCoordinator = servicesLease.coordinator

        let polkadotSignInService = PolkadotSignInService(
            polkadotHandshakeService: serviceCoordinator.polkadotHandshakeService
        )

        let storageFacade = UserDataStorageFacade.shared
        let flowState = createFlowState(
            serviceCoordinator: serviceCoordinator,
            storageFacade: storageFacade,
            userNotificationService: userNotificationService,
            foregroundVisibilityReporter: foregroundVisibilityReporter,
            spaFlowState: spaFlowState
        )

        let moduleNavigator = ModuleNavigator()
        let urlHandler = createURLHandler(
            polkadotSignInService: polkadotSignInService,
            storageFacade: storageFacade,
            serviceCoordinator: serviceCoordinator,
            flowState: flowState,
            moduleNavigator: moduleNavigator,
            hostProvider: spaFlowState.hostProvider
        )

        let browserCoordinator = createBrowserCoordinator(flowStateProvider: flowStateProvider)
        let interactor = MainTabBarInteractor(
            servicesLease: servicesLease,
            chainStatusProvider: serviceCoordinator.chainStatusProvider,
            userNotificationService: userNotificationService,
            urlHandlingService: urlHandler,
            deferredLinkHandler: deepLinkHandling,
            browserCoordinator: browserCoordinator,
            productGamePills: RootDependencyLocator.getDependency()
        )

        let qrHandler = WalletQRScanResultHandler()

        let chipViewModelFactory = SPATabChipViewModelFactory(
            flowStateProvider: flowStateProvider
        )
        let tabFactory = TabFactory(
            serviceCoordinator: serviceCoordinator,
            flowState: flowState,
            scanResultHandler: qrHandler,
            flowStateProvider: flowStateProvider,
            foregroundVisibilityReporter: foregroundVisibilityReporter
        )

        let wireframe = MainTabBarWireframe(
            serviceCoordinator: serviceCoordinator,
            tabFactory: tabFactory,
            moduleNavigator: moduleNavigator,
            windowScene: windowScene,
            rootObserver: observer
        )

        let stackName = TrUAPIBundledStack.pick.runningName
        let presenter = MainTabBarPresenter(
            interactor: interactor,
            wireframe: wireframe,
            chipViewModelFactory: chipViewModelFactory,
            fundingActivity: serviceCoordinator.fundingActivityCenter,
            stackName: stackName
        )

        interactor.presenter = presenter
        polkadotSignInService.output = interactor

        let view = MainTabBarViewController(
            presenter: presenter,
            viewFactory: tabFactory,
            browserCoordinator: browserCoordinator,
            flowStateProvider: flowStateProvider,
            stackName: stackName
        )

        qrHandler.closeEmbeddedScanner = { [weak view] in
            view?.closeScanPanel()
        }
        presenter.view = view
        presenter.configureViews()

        configurePresentationView(view: view, in: serviceCoordinator)

        return view
    }

    private static func createFlowState(
        serviceCoordinator: ServiceCoordinatorProtocol,
        storageFacade: StorageFacadeProtocol,
        userNotificationService: UserNotificationServicing,
        foregroundVisibilityReporter: PushForegroundVisibilityReporting?,
        spaFlowState: SPAFlowState
    ) -> ChatFlowState {
        let contactsRepository = storageFacade.createRepository(
            filter: nil,
            sortDescriptors: [],
            mapper: AnyCoreDataMapper(ChatContactMapper())
        )

        let messageDecoder = ChatPushMessageCoder(encryptionManager: ChatEncryptionManager())
        let notificationsCleaner = PushNotificationsCleaner(
            notificationService: userNotificationService,
            contactRepository: AnyDataProviderRepository(contactsRepository),
            messageDecoder: messageDecoder
        )

        let seenReceiptService = SeenReceiptService(
            storageFacade: storageFacade,
            sender: serviceCoordinator.chatCoordinator.outboxService,
            logger: Logger.shared
        )

        return ChatFlowState(
            extensionsRegistry: serviceCoordinator.chatExtensionsRegistry,
            callCoordinator: serviceCoordinator.callCoordinator,
            outboxService: serviceCoordinator.chatCoordinator.outboxService,
            seenReceiptService: seenReceiptService,
            attachmentUploadStateProvider: serviceCoordinator.attachmentUploadService,
            attachmentDownloadStateProvider: serviceCoordinator.attachmentDownloadService,
            foregroundVisibilityReporter: foregroundVisibilityReporter,
            audioSessionManager: serviceCoordinator.audioSessionManager,
            notificationsCleaner: notificationsCleaner,
            coinageService: serviceCoordinator.coinageService,
            networkStatusService: serviceCoordinator.networkStatusService,
            allowanceCleanupService: serviceCoordinator.allowanceManagerFacade.cleanupService,
            chatRequestCancelService: serviceCoordinator.chatRequestCancelService,
            flowState: spaFlowState
        )
    }

    @MainActor
    private static func createURLHandler(
        polkadotSignInService: PolkadotSignInService,
        storageFacade: StorageFacadeProtocol,
        serviceCoordinator: ServiceCoordinatorProtocol,
        flowState: ChatFlowState,
        moduleNavigator: ModuleNavigating,
        hostProvider: any ProductHostProviding
    ) -> URLHandlingService {
        let chatService = ChatOpenService(
            storageFacade: storageFacade,
            moduleNavigator: moduleNavigator,
            remoteContactResolver: RemoteContactOperationFactory()
        )
        #if FEATURE_SIGN_IN
            let signInHandler: [URLHandlingServiceProtocol] = [polkadotSignInService]
        #else
            let signInHandler: [URLHandlingServiceProtocol] = []
        #endif

        #if TESTNET_FEATURE
            let stackImport = StackImportModuleFactory.createPresenter()
            let stackHandler: [URLHandlingServiceProtocol] = [StackOpenService { stackImport.open(link: $0) }]
        #else
            let stackHandler: [URLHandlingServiceProtocol] = []
        #endif

        let dimHandlers: [URLHandlingServiceProtocol] = []

        let payDeeplink = PayDeeplinkService(
            coinageService: serviceCoordinator.coinageService,
            moduleNavigator: moduleNavigator
        )
        let productHandlers: [URLHandlingServiceProtocol] = [
            PocketOpenService.makeDefault(
                flowState: flowState.flowState,
                moduleNavigator: moduleNavigator
            ),
            ProductSPAOpenService(
                moduleNavigator: moduleNavigator,
                hostProvider: hostProvider
            )
        ]

        let historyStorage = W3sPaymentHistoryCoreDataStore(storageFacade: UserDataStorageFacade.shared)

        let w3sPayLauncher = W3sPayLauncher(
            coinageService: serviceCoordinator.coinageService,
            moduleNavigator: moduleNavigator,
            historyStore: historyStorage,
            logger: Logger.shared
        )
        let w3sPayDeeplink = W3sPayDeeplinkService(
            launcher: w3sPayLauncher,
            logger: Logger.shared
        )

        return URLHandlingService(children: signInHandler + stackHandler + [
            chatService
        ] + dimHandlers + [
            payDeeplink
        ] + productHandlers + [
            w3sPayDeeplink
        ])
    }

    @MainActor
    private static func createBrowserCoordinator(
        flowStateProvider: any SPAFlowStateProviding
    ) -> SPABrowserCoordinator {
        let tabManager = SPATabManager()
        return SPABrowserCoordinator(
            tabManager: tabManager,
            pool: SPAControllerPool(flowStateProvider: flowStateProvider)
        )
    }

    @MainActor
    private static func configurePresentationView(
        view: ControllerBackedProtocol,
        in serviceCoordinator: ServiceCoordinatorProtocol,
    ) {
        serviceCoordinator.accountManager.setPresentationView(view)
        serviceCoordinator.signInHostCoordinator.setPresentationView(view)
        serviceCoordinator.truapiRuntimeProvider.setPresentationView(view)
    }
}
