import BackgroundExecution
import ChainRegistry
import Foundation
import Keystore_iOS
import KeyDerivation
import Operation_iOS
import Products
import TrUAPIHost

@MainActor
protocol CoreModuleProviding: AnyObject {
    /// The process's one module. Ask only once the app is ready to launch: assembling it reads the chains
    /// and the services of the bundled stack.
    func coreModule() -> CoreModule
}

@MainActor
protocol CoreStarting {
    /// Returns at once and builds the Core in the background. A failure is logged, and the next start or
    /// the next use of the Core tries again.
    func startCore()
}

@MainActor
final class CoreModuleProvider: CoreModuleProviding {
    private let flowStateProvider: SPAFlowStateProviding
    private let logger: CoreEventLoggerProtocol
    private var assembled: CoreModule?

    init(
        flowStateProvider: SPAFlowStateProviding,
        logger: CoreEventLoggerProtocol
    ) {
        self.flowStateProvider = flowStateProvider
        self.logger = logger
    }

    func coreModule() -> CoreModule {
        if let assembled { return assembled }

        let gameReminders = ProductGameReminderCenter.makeDefault()
        let module = makeModule(gameReminders: gameReminders)
        register(module, gameReminders: gameReminders)
        assembled = module
        return module
    }

    /// Signs the core out of a wallet whose data is about to be erased. Call once the services stopped.
    func signOut() async {
        guard let runtimeProvider = assembled?.runtimeProvider else { return }

        await Task.detached { runtimeProvider.signOut() }.value
    }
}

extension CoreModuleProvider: CoreStarting {
    func startCore() {
        coreModule().start()
    }
}

private extension CoreModuleProvider {
    func makeModule(gameReminders: ProductGameReminderScheduling) -> CoreModule {
        let productFileProvider = CompositeProductFileProvider(
            dotNsContentStorage: DotNsContentStorage(),
            chatScriptStorage: FileChatScriptStorage(),
            contentHashCache: ContentHashCache.shared
        )
        // Host-level core confirmations present from the main tab bar, which attaches itself here. Until
        // then they deny.
        let confirmationRouter = ProductRoutersFacade.sso()
        let workerContexts = ProductWorkerContexts { [router = confirmationRouter.productsRouter] in
            router.presentationView
        }
        let fundingService = FundingService(logger: logger)
        let stackNotices = StackNoticeModuleFactory.createModule()
        let workerBuilder = makeWorkerBuilder(
            productFileProvider: productFileProvider,
            contexts: workerContexts,
            gameReminders: gameReminders
        )

        return CoreModule(
            runtimeProvider: makeRuntimeProvider(
                confirmationRouter: confirmationRouter,
                workerBuilder: workerBuilder,
                fundingService: fundingService,
                stackStatuses: stackNotices.statuses
            ),
            workerContexts: workerContexts,
            productFileProvider: productFileProvider,
            fundingService: fundingService,
            stackNotices: stackNotices.presenter,
            logger: logger
        )
    }

    func makeWorkerBuilder(
        productFileProvider: ChatProductFileProviding,
        contexts: ProductWorkerContexts,
        gameReminders: ProductGameReminderScheduling
    ) -> TrUAPIWorkerBuilder {
        let flowState = flowStateProvider.flowState()

        return TrUAPIWorkerBuilder(
            contentLoader: flowState.contentLoader,
            dotNsResolver: flowState.dotNsResolver,
            productFileProvider: productFileProvider,
            contexts: contexts,
            services: ProductExecutionServices(
                hostProvider: flowState.hostProvider,
                gameReminders: gameReminders,
                logger: logger
            )
        )
    }

    func makeRuntimeProvider(
        confirmationRouter: ProductRoutersFacadeProtocol,
        workerBuilder: TrUAPIWorkerBuilder,
        fundingService: FundingService,
        stackStatuses: StackStatusReceiving
    ) -> TrUAPIHostRuntimeProvider {
        TrUAPIHostRuntimeProvider(
            chainRegistry: ChainRegistryFacade.sharedRegistry,
            entropyManager: RootEntropyManager.shared,
            settingsManager: SettingsManager.shared,
            coreStorage: TrUAPILocalStorage.createCoreLocalStorage(),
            confirmationRouterFacade: confirmationRouter,
            workerEngine: WebViewWorkerHost(builder: workerBuilder),
            fundingHandler: fundingService,
            remoteConfig: FirebaseFacade.shared,
            launchServices: TrUAPIBundledStack.openedServices?.services,
            stackNotices: stackStatuses,
            contacts: SessionContacts(
                bridge: AppContactsHostBridge(
                    repositoryFactory: ChatContactRepositoryFactory(),
                    operationQueue: OperationManagerFacade.sharedDefaultQueue,
                    routerFacade: confirmationRouter
                ),
                dataProviderFactory: ChatContactDataProviderFactory(),
                logger: logger
            ),
            logger: logger
        )
    }

    /// The root locator lets the SPA factory and product updates reach the same Core as Chat.
    func register(_ module: CoreModule, gameReminders: ProductGameReminderCenter) {
        RootDependencyLocator.setDependency(gameReminders as ProductGameReminderScheduling)
        RootDependencyLocator.setDependency(gameReminders as ProductGamePillProviding)
        RootDependencyLocator.setDependency(module.runtimeProvider as TrUAPIHostRuntimeProviding)
        RootDependencyLocator.setDependency(
            PublicProfileAvatarViewModelFactory(runtimeProvider: module.runtimeProvider)
                as PublicProfileAvatarViewModelMaking
        )
        CoreDurableRecoveryTask.shared.attach(
            module.runtimeProvider,
            executor: ConnectionRetainingExecutor(provider: ChainRegistryFacade.sharedRegistry)
        )
    }
}
