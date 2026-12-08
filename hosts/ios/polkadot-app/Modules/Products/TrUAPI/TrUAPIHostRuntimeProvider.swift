import AsyncExtensions
import Foundation
import UIKit
import UIKitExt
import TrUAPIHost
import ChainRegistry
import Foundation_iOS
import FoundationExt
import Products
import SubstrateSdk
import KeyDerivation
import Keystore_iOS
import Coinage

/// Vends the process-wide ``TrUAPIHostRuntime``. Product executions open off
/// the single shared runtime, so its authentication and core services are
/// shared across every SPA and chat product.
protocol TrUAPIHostRuntimeProviding: AnyObject, Sendable {
    /// Return the shared runtime, building and activating its local session on
    /// first use. Subsequent calls return the cached instance.
    func sharedRuntime() throws -> TrUAPIHostRuntime

    /// Settings must bind reads and writes to the account that rendered the row.
    func automaticUploadScope() throws -> TrUAPIAutomaticUploadScope?
    func observeAuthorizationScope() -> AsyncStream<UUID>
    func setAuthorizationAvailable(_ available: Bool)

    func setCoinageAvailable(_ available: Bool)

    /// Anchor the host's core confirmations (signing, permission prompts) to
    /// the given view. Until it is attached, host-level prompts deny.
    @MainActor func setPresentationView(_ view: ControllerBackedProtocol)

    /// The view the host's own prompts present from, once attached.
    @MainActor var presentationView: ControllerBackedProtocol? { get }

    /// Attach what runs product workers when the core's reference ledger asks
    /// for them. Called once at startup, before the runtime is first built.
    func attach(workerManager: any TrUAPIWorkerManaging)
}

struct TrUAPIAutomaticUploadScope: Equatable, Sendable {
    let generation: UUID
    let rootPublicKey: Data
    let bulletinGenesis: Data
}

/// Lazily builds one ``TrUAPIHostRuntime`` from host identity + the stack the
/// build bundles + the local session secret, activates the local session once,
/// and caches it. Lazy so startup is not blocked and the runtime is only
/// assembled once a session secret exists.
final class TrUAPIHostRuntimeProvider: TrUAPIHostRuntimeProviding, @unchecked Sendable {
    private let chainRegistry: ChainRegistryProtocol
    private let entropyManager: RootEntropyManaging
    private let settingsManager: SettingsManagerProtocol
    private let coreStorage: TrUAPILocalStoring
    private let confirmationRouterFacade: ProductRoutersFacadeProtocol
    private let backedUpInstallation = TrUAPIBackedUpInstallation()
    private let tldProvider: DotNsTldProviding
    private let remoteConfig: RemoteConfigObserving?
    private let appliedConfig: () -> RemoteAppConfig?
    private let deviceEncryptionKeys: DeviceEncryptionKeyManager
    private let logger: CoreEventLoggerProtocol
    private let coinageAdapter: TrUAPINativeCoinage

    private let lock = NSLock()
    private var cachedRuntime: TrUAPIHostRuntime?
    private var authorizationAvailable = false
    private var authorizationGeneration = UUID()
    private var authorizationObservers: [UUID: AsyncStream<UUID>.Continuation] = [:]
    private var contactsChangeNotifier: ContactsChangeNotifier?
    private var fundingProvidersObservation: Task<Void, Never>?

    /// Set once at startup, before any product opens. The runtime is built on
    /// first use, which is long after, so the manager is in place by then.
    private var workerManager: (any TrUAPIWorkerManaging)?

    /// Set once at startup, after the payment engines are assembled. Installed on the runtime when
    /// it is built, or right away if it already is.
    private var paymentsBridge: RustPaymentsBridge?

    init(
        chainRegistry: ChainRegistryProtocol,
        entropyManager: RootEntropyManaging,
        settingsManager: SettingsManagerProtocol,
        coreStorage: TrUAPILocalStoring,
        confirmationRouterFacade: ProductRoutersFacadeProtocol,
        coinageService: any CoinageServicing,
        storageFacade: StorageFacadeProtocol,
        tldProvider: DotNsTldProviding = DotNsTldProviderFacade.shared,
        remoteConfig: RemoteConfigObserving? = nil,
        appliedConfig: @escaping () -> RemoteAppConfig? = { AppConfigProvider.shared.getRemoteConfig() },
        deviceEncryptionKeys: DeviceEncryptionKeyManager = .shared,
        logger: CoreEventLoggerProtocol
    ) {
        self.chainRegistry = chainRegistry
        self.entropyManager = entropyManager
        self.settingsManager = settingsManager
        self.coreStorage = coreStorage
        self.confirmationRouterFacade = confirmationRouterFacade
        self.tldProvider = tldProvider
        self.remoteConfig = remoteConfig
        self.appliedConfig = appliedConfig
        self.deviceEncryptionKeys = deviceEncryptionKeys
        self.logger = logger
        // CoinageService is assembled for this wallet/chain. Live configuration may not relabel that instance.
        let boundScope = try? Self.makeNativeCoinageScope(chainRegistry: chainRegistry, entropyManager: entropyManager)
        coinageAdapter = TrUAPINativeCoinage(
            service: coinageService,
            storageFacade: storageFacade,
            scope: {
                guard let boundScope else {
                    throw HostRejection.Rejected(reason: "Native Coinage wallet session unavailable")
                }
                let currentScope = try Self.makeNativeCoinageScope(
                    chainRegistry: chainRegistry,
                    entropyManager: entropyManager
                )
                guard currentScope == boundScope else {
                    throw HostRejection.Rejected(reason: "Native Coinage wallet session unavailable")
                }
                return boundScope
            },
            confirmationPresenter: TrUAPIConfirmationPresenter(routerFacade: confirmationRouterFacade)
        )
    }

    deinit {
        // The runtime can outlive its provider. It retains the adapter, not an authorization lease.
        coinageAdapter.setAvailable(false)
        fundingProvidersObservation?.cancel()
        for observer in authorizationObservers.values {
            observer.finish()
        }
    }

    @MainActor
    func setPresentationView(_ view: ControllerBackedProtocol) {
        confirmationRouterFacade.setPresentationView(view)
    }

    func setCoinageAvailable(_ available: Bool) {
        coinageAdapter.setAvailable(available)
    }
    @MainActor
    var presentationView: ControllerBackedProtocol? {
        confirmationRouterFacade.productsRouter.presentationView
    }

    func attach(workerManager: any TrUAPIWorkerManaging) {
        lock.lock()
        defer { lock.unlock() }

        self.workerManager = workerManager
    }

    /// Serve top-ups, payments and balance to the core from `paymentsSupport`. Approvals and
    /// privacy warnings are presented like the core's own host-level prompts.
    func attach(paymentsSupport: PaymentsSupport, hostProvider: ProductHostProviding) {
        backedUpInstallation.attach(paymentsSupport.coinageService.backedUpInstallationProvider)
        let productsRouter = confirmationRouterFacade.productsRouter
        let bridge = RustPaymentsBridge(
            payments: ProductPayments(
                support: paymentsSupport,
                approvalRequester: PaymentApprovalRequesterFactory.create(
                    router: productsRouter,
                    fundingProvider: FundingDomainProvider(hostProvider: hostProvider)
                ),
                privacyConfirmer: PaymentPrivacyConfirmer(router: productsRouter),
                recyclingStrategy: CoinageRecyclingStrategyStore.shared
            ),
            logger: logger
        )

        lock.lock()
        defer { lock.unlock() }

        guard paymentsBridge == nil else { return }
        paymentsBridge = bridge
        if let cachedRuntime {
            bridge.install(on: cachedRuntime)
        }
    }

    func setAuthorizationAvailable(_ available: Bool) {
        lock.withLock {
            guard authorizationAvailable != available else { return }
            authorizationAvailable = available
            authorizationGeneration = UUID()
            for observer in authorizationObservers.values {
                observer.yield(authorizationGeneration)
            }
        }
    }

    func sharedRuntime() throws -> TrUAPIHostRuntime {
        lock.lock()
        defer { lock.unlock() }

        if let cachedRuntime {
            return cachedRuntime
        }

        let secret = try entropyManager.fetchRootEntropy()
        let networkSuffix = try tldProvider.currentTldOrError()
        let handedOverKey = try deviceEncryptionKeys.keyToHandOver()
        let runtimeConfig = try Self.makeRuntimeConfig(
            secret: secret,
            liteUsername: settingsManager.string(for: .username),
            networkSuffix: networkSuffix,
            coinageInstanceId: appliedConfig()?.coinageInstanceId,
            databaseDirectory: Self.coreDatabaseDirectory(),
            deviceEncryptionKey: handedOverKey
        )

        let chainConnections = TrUAPIV2SpecConnectionPool(
            chainRegistry: chainRegistry,
            applicationHandler: ApplicationHandler(),
            dateProvider: NowDateProvider(),
            logger: logger
        )

        let bridge = RustHostRuntimeBridge(
            chainRegistry: chainRegistry,
            coreStorage: coreStorage,
            chainConnections: chainConnections,
            confirmationPresenter: TrUAPIConfirmationPresenter(routerFacade: confirmationRouterFacade),
            chatFiles: TrUAPINativeChatFiles.shared,
            workerManager: workerManager,
            backedUpInstallation: backedUpInstallation,
            encryptedStorage: TrUAPIEncryptedStorage(keychain: Keychain()),
            logger: logger
        )

        // Always register native custody, including while the service is unavailable.
        // Temporary unavailability must never opt this host into Rust purse storage.
        let runtime = try TrUAPIHostRuntime(bridge: bridge, runtimeConfig: runtimeConfig, nativeWallet: coinageAdapter)
        if handedOverKey != nil {
            deviceEncryptionKeys.forgetHandedOverKey()
        }
        bridge.attach(runtime)
        // Before any product execution opens, so a product never sees the
        // window where the host lists no contacts.
        let contactsBridge = AppContactsHostBridge(
            repositoryFactory: ChatContactRepositoryFactory(),
            operationQueue: OperationManagerFacade.sharedDefaultQueue,
            routerFacade: confirmationRouterFacade
        )
        runtime.setContacts(contactsBridge)
        runtime.setScanner(AppScannerHostBridge(
            routerFacade: confirmationRouterFacade,
            visibility: ProductVisibility(application: UIApplication.shared)
        ))
        paymentsBridge?.install(on: runtime)
        // Also before any execution opens: the core offers only the providers
        // the host lists, the ones `funding_config` names.
        listFundingProviders(on: runtime)
        contactsChangeNotifier = ContactsChangeNotifier(
            dataProviderFactory: ChatContactDataProviderFactory(),
            logger: logger,
            onSnapshot: { [weak contactsBridge] contacts in
                contactsBridge?.update(contacts: contacts)
            },
            onRemoval: { [weak runtime] in
                runtime?.notifyContactsChanged()
            }
        )
        try runtime.activateLocalSession(secret: secret, liteUsername: settingsManager.string(for: .username))

        cachedRuntime = runtime
        return runtime
    }

    func observeAuthorizationScope() -> AsyncStream<UUID> {
        let id = UUID()
        let (stream, continuation) = AsyncStream<UUID>.makeStream(bufferingPolicy: .bufferingNewest(1))
        continuation.onTermination = { [weak self] _ in
            _ = self?.lock.withLock { self?.authorizationObservers.removeValue(forKey: id) }
        }
        lock.withLock {
            authorizationObservers[id] = continuation
            continuation.yield(authorizationGeneration)
        }
        return stream
    }

    func automaticUploadScope() throws -> TrUAPIAutomaticUploadScope? {
        guard lock.withLock({ authorizationAvailable }) else { return nil }
        let runtime = try sharedRuntime()
        return try lock.withLock {
            guard authorizationAvailable,
                  let bulletinGenesis = runtime.currentBulletinGenesis(),
                  let rootPublicKey = runtime.currentSessionPublicKey() else { return nil }
            // A retained provider must never label its old runtime as a newly selected wallet.
            let wallet = DynamicDerivedWallet(derivationPath: nil, entropyManager: entropyManager)
            guard try wallet.getRawPublicKey() == rootPublicKey else { return nil }
            return TrUAPIAutomaticUploadScope(
                generation: authorizationGeneration,
                rootPublicKey: rootPublicKey,
                bulletinGenesis: bulletinGenesis
            )
        }
    }
}

extension TrUAPIHostRuntimeProvider {
    private static func makeNativeCoinageScope(
        chainRegistry: ChainRegistryProtocol,
        entropyManager: RootEntropyManaging
    ) throws -> NativeCoinageScope {
        let chain = try chainRegistry.getChainOrError(for: AppConfig.Assets.mainAsset.chainId)
        guard let genesis = chain.explicitGenesisHash else {
            throw HostRejection.Rejected(reason: "Native Coinage chain unavailable")
        }
        let wallet = DynamicDerivedWallet(derivationPath: nil, entropyManager: entropyManager)
        return try NativeCoinageScope(
            rootPublicKey: wallet.getRawPublicKey(),
            genesisHash: Data(hexString: genesis),
            coinageInstanceId: AppConfig.Coinage.instanceId
        )
    }

    /// Assemble the immutable host-wide config. Every chain fact the core uses
    /// comes from the stack this build bundles, ``TrUAPIBundledStack/current``.
    /// `networkSuffix` is the dotNS TLD the app's own built-in accounts derive
    /// from, which names the products backing the pinned Pocket cards.
    static func makeRuntimeConfig(
        secret: Data,
        liteUsername: String?,
        networkSuffix: String,
        coinageInstanceId: UInt32? = nil,
        databaseDirectory: String,
        deviceEncryptionKey: Data?
    ) throws -> HostRuntimeConfig {
        let bundle = Bundle.main
        let version = bundle.appVersion.map { version in
            bundle.appBuild.map { "\(version) (\($0))" } ?? version
        }

        return try HostRuntimeConfig(
            hostName: "Polkadot App",
            hostVersion: version,
            platformType: "ios",
            platformVersion: UIDevice.current.systemVersion,
            stack: TrUAPIBundledStack.current.load(),
            databaseDirectory: databaseDirectory,
            pinnedPocketCards: AssetPinnedPocketCards(tld: networkSuffix).cards(),
            localSessionSecret: secret,
            localSessionLiteUsername: liteUsername,
            deviceEncryptionKey: deviceEncryptionKey,
            coinageInstanceId: coinageInstanceId
        )
    }

    /// The core database directory under Application Support, created if
    /// needed and excluded from backup: a durable-transaction ledger restored
    /// onto another device would act on transactions that already settled.
    static func coreDatabaseDirectory(fileManager: FileManager = .default) throws -> String {
        var directory = try fileManager
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("truapi", isDirectory: true)
        try fileManager.createDirectory(at: directory, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try directory.setResourceValues(values)
        return directory.path
    }
}

private extension TrUAPIHostRuntimeProvider {
    /// List the providers `funding_config` names once per launch: the config
    /// already applied, or else the first one remote config delivers, as it
    /// usually lands after the runtime is built. Later refreshes are not
    /// followed until known products carry the funding providers.
    func listFundingProviders(on runtime: TrUAPIHostRuntime) {
        if let config = appliedConfig() {
            apply(publishedNames: config.fundingProviders, on: runtime)
            return
        }
        apply(publishedNames: [], on: runtime)

        guard let stream = remoteConfig?.remoteConfigStream() else { return }

        fundingProvidersObservation?.cancel()
        fundingProvidersObservation = Task { [weak self, weak runtime] in
            do {
                for try await config in stream {
                    guard let self, let runtime, !Task.isCancelled else { return }

                    apply(publishedNames: config.fundingProviders, on: runtime)
                    return
                }
            } catch {
                self?.logger.error("[truapi] funding providers stopped following remote config: \(error)")
            }
        }
    }

    func apply(publishedNames: [String], on runtime: TrUAPIHostRuntime) {
        runtime.setFundingProviderConfig(publishedNames: publishedNames)
    }
}
