import struct TrUAPIHost.ProductId
import Foundation
import Keystore_iOS
import KeyDerivation
import Products
import ChainRegistry
import BulletinChain
import DesignSystem

enum DefaultProductWorkerFactoryError: Error {
    case noWorker(ProductId)
    case dependenciesUnavailable
    case invalidNativeApi
}

/// Boots the product's shared worker for ``ProductWorkerManager``. Declared
/// background-only workers use the Rust product boundary; the legacy Chat
/// worker path keeps its existing native API and messaging lifecycle.
final class DefaultProductWorkerFactory: ProductWorkerFactory, @unchecked Sendable {
    private let contentLoader: ProductContentLoading
    private let productFileProvider: ChatProductFileProviding
    private let nativeScriptsFactory: ChatScriptsMaking
    private let chainRegistry: ChainRegistryProtocol
    private let usernameStorage: UsernameStoring
    private let hostProvider: ProductHostProviding
    private let notificationService: UserNotificationServicing
    private let entropyManager: RootEntropyManaging
    private let settingsManager: SettingsManagerProtocol
    private let substrateStorageFacade: StorageFacadeProtocol
    private let accountManager: ProductsAccountManaging
    private let vrfRepo: BandersnatchManagerRepositoryProtocol
    private let workerOperations: ProductWorkerOperating
    private let logger: LoggerProtocol

    init(
        contentLoader: ProductContentLoading,
        productFileProvider: ChatProductFileProviding,
        chainRegistry: ChainRegistryProtocol,
        usernameStorage: UsernameStoring,
        hostProvider: ProductHostProviding,
        accountManager: ProductsAccountManaging,
        workerOperations: ProductWorkerOperating,
        nativeScriptsFactory: ChatScriptsMaking = ChatNativeRuntimeScriptsFactory(),
        notificationService: UserNotificationServicing = UserNotificationService.shared,
        entropyManager: RootEntropyManaging = RootEntropyManager.shared,
        settingsManager: SettingsManagerProtocol = SettingsManager.shared,
        substrateStorageFacade: StorageFacadeProtocol = SubstrateDataStorageFacade.shared,
        vrfRepo: BandersnatchManagerRepositoryProtocol = .shared,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.contentLoader = contentLoader
        self.productFileProvider = productFileProvider
        self.chainRegistry = chainRegistry
        self.usernameStorage = usernameStorage
        self.hostProvider = hostProvider
        self.accountManager = accountManager
        self.workerOperations = workerOperations
        self.nativeScriptsFactory = nativeScriptsFactory
        self.notificationService = notificationService
        self.entropyManager = entropyManager
        self.settingsManager = settingsManager
        self.substrateStorageFacade = substrateStorageFacade
        self.vrfRepo = vrfRepo
        self.logger = logger
    }

    func startWorker(productId: ProductId) async throws -> ProductWorkerRunning {
        let resolved = try await contentLoader.openWorker(productId, policy: .attempts(3))

        guard let source = workerSource(for: resolved) else {
            throw DefaultProductWorkerFactoryError.noWorker(productId)
        }

        let engineContext = try ChatProductEngineFactory.makeContext(
            source: source,
            productFileProvider: productFileProvider,
            logger: logger
        )

        if resolved.executables.worker?.serves(.chat) == false {
            guard let runtimeProvider: TrUAPIHostRuntimeProviding = RootDependencyLocator.getDependency() else {
                throw DefaultProductWorkerFactoryError.dependenciesUnavailable
            }
            let environment = RustRuntimeEnvironment(
                runtime: try runtimeProvider.sharedRuntime(),
                chainRegistry: chainRegistry,
                notificationScheduler: ProductNotificationScheduler.shared,
                gameReminders: nil,
                ipfsFetcher: IpfsFetcher(ipfsBaseURL: AppConfig.KnownIPFS.main),
                hostProvider: hostProvider,
                themeManager: ThemeManager.shared,
                logger: Logger.shared
            )
            let execution = try await environment.makeWorkerExecution(
                productId: productId, routers: ProductRoutersFacade.worker()
            )
            let worker = TrUAPIWorkerRuntime(
                productUrl: engineContext.productUrl,
                executionModel: execution,
                engineFactory: engineContext.engineFactory,
                logger: logger
            )
            do {
                try await worker.start { [weak worker] in Task { await worker?.dispose() } }
            } catch {
                await worker.dispose()
                throw error
            }
            return worker
        }

        let nativeApi = try makeNativeApi(productId: productId)
        let scriptExecutor = ProductsScriptExecutor(
            productUrl: engineContext.productUrl,
            scriptsFactory: nativeScriptsFactory,
            engineFactory: engineContext.engineFactory,
            logger: logger
        )

        try await scriptExecutor.initializeBot(nativeApi: nativeApi.api)

        return ProductScriptWorker(
            scriptExecutor: scriptExecutor,
            nativeApi: nativeApi.api,
            routers: nativeApi.routers
        )
    }
}

private extension DefaultProductWorkerFactory {
    func makeNativeApi(productId: ProductId) throws -> (api: ProductsNativeApi, routers: ProductRoutersFacadeProtocol) {
        guard let truApiDependencies: TruApiDependenciesLocator = RootDependencyLocator.getDependency() else {
            throw DefaultProductWorkerFactoryError.dependenciesUnavailable
        }

        let resourceKeyManager = ProductResourceKeyManager(
            keychain: Keychain(),
            userDefaults: SharedContainerGroup.userDefaults
        )

        let sponsorFactory = try HostTransactionSponsorFactory(
            accountManager: accountManager,
            resourceKeyManager: resourceKeyManager,
            chainRegistry: chainRegistry,
            keyResolver: vrfRepo.keyResolver(),
            logger: logger
        )

        let nativeApiFactory = ProductsNativeApiFactory(
            chainRegistry: chainRegistry,
            usernameStorage: usernameStorage,
            localStorage: ProductsLocalStorage(productId: productId, settingsManager: settingsManager),
            notificationService: notificationService,
            entropyManager: entropyManager,
            dependencyLocator: truApiDependencies,
            accountManager: accountManager,
            resourceKeyManager: resourceKeyManager,
            sponsorFactory: sponsorFactory,
            substrateStorageFacade: substrateStorageFacade,
            hostProvider: hostProvider,
            workerOperations: workerOperations
        )

        let routers = ProductRoutersFacade.worker()
        let api = nativeApiFactory.makeApi(productId: productId, routers: routers)

        guard let concrete = api as? ProductsNativeApi else {
            throw DefaultProductWorkerFactoryError.invalidNativeApi
        }

        return (concrete, routers)
    }

    func workerSource(for resolved: ResolvedProduct) -> ProductWorkerSource? {
        ProductWorkerSource.published(for: resolved)
            ?? ProductWorkerSource.installedByHand(for: resolved) {
                productFileProvider.manualScriptEntryPath(productId: $0)
        }
    }
}
