import AsyncExtensions
import Coinage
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

/// Shares one ``TrUAPIHostRuntime`` across the app's products and Dashboard sessions.
protocol TrUAPIHostRuntimeProviding: AnyObject, Sendable, ProductWorkerReloading {
    /// Return the shared runtime, building and activating its local session on
    /// first use. Subsequent calls return the cached instance.
    func sharedRuntime() throws -> TrUAPIHostRuntime

    /// Anchor the host's core confirmations (signing, permission prompts) to
    /// the given view. Until it is attached, host-level prompts deny.
    @MainActor func setPresentationView(_ view: ControllerBackedProtocol)
}

/// Builds one ``TrUAPIHostRuntime`` from host identity + the stack the build
/// bundles + the local session secret, activates the local session, and caches
/// it until ``shutDown()``. A build that fails is tried again by the next
/// caller.
///
/// Dashboard sessions come and go, one at a time: each attaches what the runtime
/// is served from, and detaches it when its services stop.
final class TrUAPIHostRuntimeProvider: TrUAPIHostRuntimeProviding, @unchecked Sendable {
    private let chainRegistry: ChainRegistryProtocol
    private let entropyManager: RootEntropyManaging
    private let settingsManager: SettingsManagerProtocol
    private let coreStorage: TrUAPILocalStoring
    private let confirmationRouterFacade: ProductRoutersFacadeProtocol
    private let workerEngine: any WorkerEngine
    private let backedUpInstallation = TrUAPIBackedUpInstallation()
    private let fundingHandler: FundingCoreEventHandling
    private let remoteConfig: RemoteConfigObserving?
    private let appliedConfig: () -> RemoteAppConfig?
    private let deviceEncryptionKeys: DeviceEncryptionKeyManager
    private let launchServices: StackServices?
    private let stackNotices: StackStatusReceiving
    private let contacts: AppContactsHostBridge
    private let contactsDataProviderFactory: ChatContactDataProviderMaking
    private let databaseDirectory: () throws -> String
    private let logger: CoreEventLoggerProtocol

    private let lock = NSLock()
    private var cachedRuntime: TrUAPIHostRuntime?
    private var isShutDown = false
    private var contactsSnapshotObserver: ContactsSnapshotObserver?
    private var fundingProvidersObservation: Task<Void, Never>?

    /// Installed on the runtime when it is built. Its calls wait until payments are attached.
    let paymentsBridge: RustPaymentsBridge

    init(
        chainRegistry: ChainRegistryProtocol,
        entropyManager: RootEntropyManaging,
        settingsManager: SettingsManagerProtocol,
        coreStorage: TrUAPILocalStoring,
        confirmationRouterFacade: ProductRoutersFacadeProtocol,
        workerEngine: any WorkerEngine,
        fundingHandler: FundingCoreEventHandling,
        remoteConfig: RemoteConfigObserving? = nil,
        appliedConfig: @escaping () -> RemoteAppConfig? = { AppConfigProvider.shared.getRemoteConfig() },
        deviceEncryptionKeys: DeviceEncryptionKeyManager = .shared,
        launchServices: StackServices?,
        stackNotices: StackStatusReceiving,
        contacts: AppContactsHostBridge,
        contactsDataProviderFactory: ChatContactDataProviderMaking,
        databaseDirectory: @escaping () throws -> String = { try TrUAPIHostRuntimeProvider.coreDatabaseDirectory() },
        logger: CoreEventLoggerProtocol
    ) {
        self.chainRegistry = chainRegistry
        self.entropyManager = entropyManager
        self.settingsManager = settingsManager
        self.coreStorage = coreStorage
        self.confirmationRouterFacade = confirmationRouterFacade
        self.workerEngine = workerEngine
        self.fundingHandler = fundingHandler
        self.remoteConfig = remoteConfig
        self.appliedConfig = appliedConfig
        self.deviceEncryptionKeys = deviceEncryptionKeys
        self.launchServices = launchServices
        self.stackNotices = stackNotices
        self.contacts = contacts
        self.contactsDataProviderFactory = contactsDataProviderFactory
        self.databaseDirectory = databaseDirectory
        self.logger = logger
        paymentsBridge = RustPaymentsBridge(logger: logger)
    }

    deinit {
        fundingProvidersObservation?.cancel()
    }

    @MainActor
    func setPresentationView(_ view: ControllerBackedProtocol) {
        confirmationRouterFacade.setPresentationView(view)
    }

    func reloadWorker(of productId: ProductId) {
        let runtime = lock.withLock { cachedRuntime }
        runtime?.reloadWorker(productId: productId)
    }

    /// Serve top-ups, payments and balance to the core from `paymentsSupport`. Approvals and
    /// privacy warnings are presented like the core's own host-level prompts.
    func attach(paymentsSupport: PaymentsSupport) {
        let productsRouter = confirmationRouterFacade.productsRouter
        attach(
            payments: ProductPayments(
                support: paymentsSupport,
                approvalRequester: PaymentApprovalRequesterFactory.create(
                    router: productsRouter,
                    paymentsSupport: paymentsSupport,
                    chainRegistry: chainRegistry
                ),
                privacyConfirmer: PaymentPrivacyConfirmer(router: productsRouter),
                recyclingStrategy: CoinageRecyclingStrategyStore.shared
            ),
            backedUpInstallation: paymentsSupport.coinageService.backedUpInstallationProvider
        )
    }

    func attach(
        payments: any ProductPaymentServing,
        backedUpInstallation: any CoinageBackedUpInstallationProviding
    ) {
        self.backedUpInstallation.attach(backedUpInstallation)
        paymentsBridge.attach(payments)
    }

    /// Payment and installation calls wait for the next session.
    func detach() {
        paymentsBridge.detach()
        backedUpInstallation.detach()
    }

    /// For a factory reset: stops the runtime and lets go of it, and builds no other. Blocks, and
    /// waits for a build that is running.
    func shutDown() {
        let runtime = lock.withLock {
            isShutDown = true
            fundingProvidersObservation?.cancel()
            fundingProvidersObservation = nil
            contactsSnapshotObserver = nil
            let runtime = cachedRuntime
            cachedRuntime = nil
            return runtime
        }
        runtime?.shutdownProductWorkers()
        runtime?.disconnect()
        paymentsBridge.cancelWaitingCalls()
        backedUpInstallation.cancelWaitingCalls()
        fundingHandler.detach()
    }

    func sharedRuntime() throws -> TrUAPIHostRuntime {
        lock.lock()
        defer { lock.unlock() }

        if let cachedRuntime {
            return cachedRuntime
        }
        guard !isShutDown else { throw CancellationError() }

        let runtime = try buildRuntime()
        cachedRuntime = runtime
        fundingHandler.attach(runtime: runtime)
        return runtime
    }
}

private extension TrUAPIHostRuntimeProvider {
    func buildRuntime() throws -> TrUAPIHostRuntime {
        let secret = try entropyManager.fetchRootEntropy()
        let handedOverKey = try deviceEncryptionKeys.keyToHandOver()
        let runtimeConfig = try Self.makeRuntimeConfig(
            session: LocalSession(
                secret: secret,
                liteUsername: settingsManager.string(for: .username),
                deviceEncryptionKey: handedOverKey
            ),
            databaseDirectory: databaseDirectory(),
            materialsEnabled: appliedConfig()?.materialsEnabled ?? false,
            launchServices: launchServices
        )

        let chainConnections = TrUAPIV2SpecConnectionPool(
            chainRegistry: chainRegistry,
            applicationHandler: ApplicationHandler(),
            dateProvider: NowDateProvider()
        )

        let bridge = RustHostRuntimeBridge(
            chainRegistry: chainRegistry,
            coreStorage: coreStorage,
            chainConnections: chainConnections,
            confirmationPresenter: TrUAPIConfirmationPresenter(routerFacade: confirmationRouterFacade),
            backedUpInstallation: backedUpInstallation,
            encryptedStorage: TrUAPIEncryptedStorage(keychain: Keychain()),
            logger: logger
        )

        let runtime = try TrUAPIHostRuntime(bridge: bridge, runtimeConfig: runtimeConfig, workerEngine: workerEngine)
        if handedOverKey != nil {
            deviceEncryptionKeys.forgetHandedOverKey()
        }
        bridge.attach(runtime)
        installHostBridges(on: runtime, hostBridge: bridge)
        contactsSnapshotObserver = ContactsSnapshotObserver(
            dataProviderFactory: contactsDataProviderFactory,
            logger: logger,
            onSnapshot: { [weak contacts] snapshot in
                contacts?.update(contacts: snapshot)
            }
        )
        try runtime.activateLocalSession(secret: secret, liteUsername: settingsManager.string(for: .username))
        return runtime
    }

    func installHostBridges(on runtime: TrUAPIHostRuntime, hostBridge: RustHostRuntimeBridge) {
        // Before any product execution opens, so a product never sees the
        // window where the host lists no contacts.
        runtime.setContacts(contacts)
        runtime.setScanner(AppScannerHostBridge(
            routerFacade: confirmationRouterFacade,
            visibility: ProductVisibility(application: UIApplication.shared)
        ))
        runtime.setStack(AppStackHostBridge(notices: stackNotices))
        paymentsBridge.install(on: runtime)
        // Also before any execution opens, so a product's Funding request
        // never answers unsupported. The core offers only the providers the
        // host lists: the ones `funding_config` names.
        runtime.setFunding(AppFundingHostBridge(handler: fundingHandler))
        hostBridge.onWorkerCrashing { [weak fundingHandler] productId in
            fundingHandler?.workerCrashing(productId: productId)
        }
        listFundingProviders(on: runtime)
    }
}

extension TrUAPIHostRuntimeProvider {
    struct LocalSession {
        let secret: Data
        let liteUsername: String?
        let deviceEncryptionKey: Data?
    }

    /// Assemble the immutable host-wide config. Every chain fact the core uses
    /// comes from the stack ``TrUAPIBundledStack`` bundles: the copy this build
    /// ships, or a newer one the core fetched and stored.
    /// `materialsEnabled` holds for the whole launch: with false the core draws
    /// every Materials node Plain.
    static func makeRuntimeConfig(
        session: LocalSession,
        databaseDirectory: String,
        materialsEnabled: Bool,
        launchServices: StackServices?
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
            stack: TrUAPIBundledStack.load(),
            databaseDirectory: databaseDirectory,
            // The app does not report its installation status to the core yet. Any other status would block purse
            // calls.
            installationStatus: .active,
            materialsEnabled: materialsEnabled,
            localSessionSecret: session.secret,
            localSessionLiteUsername: session.liteUsername,
            deviceEncryptionKey: session.deviceEncryptionKey,
            launchServices: launchServices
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
