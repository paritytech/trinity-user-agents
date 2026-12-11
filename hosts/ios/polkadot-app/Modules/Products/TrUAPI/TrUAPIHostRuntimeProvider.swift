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

/// Vends the process-wide ``TrUAPIHostRuntime``. Product executions open off
/// the single shared runtime, so its authentication and core services are
/// shared across every SPA and chat product.
protocol TrUAPIHostRuntimeProviding: AnyObject, Sendable {
    /// Return the shared runtime, building and activating its local session on
    /// first use. Subsequent calls return the cached instance.
    func sharedRuntime() async throws -> TrUAPIHostRuntime

    /// Anchor the host's core confirmations (signing, permission prompts) to
    /// the given view. Until it is attached, host-level prompts deny.
    @MainActor func setPresentationView(_ view: ControllerBackedProtocol)

    /// The view the host's own prompts present from, once attached.
    @MainActor var presentationView: ControllerBackedProtocol? { get }

    /// Attach what runs product workers when the core's reference ledger asks
    /// for them. Called once at startup, before the runtime is first built.
    func attach(workerManager: any TrUAPIWorkerManaging)
}

/// Builds one ``TrUAPIHostRuntime`` from host identity + the stack the build
/// bundles + the local session secret, activates the local session once, and
/// caches it. Built off the main thread by ``setup()``, or on first use
/// before that, so startup is not blocked.
final class TrUAPIHostRuntimeProvider: TrUAPIHostRuntimeProviding, @unchecked Sendable {
    private let chainRegistry: ChainRegistryProtocol
    private let entropyManager: RootEntropyManaging
    private let settingsManager: SettingsManagerProtocol
    private let coreStorage: TrUAPILocalStoring
    private let confirmationRouterFacade: ProductRoutersFacadeProtocol
    private let backedUpInstallation = TrUAPIBackedUpInstallation()
    private let fundingHandler: FundingCoreEventHandling
    private let remoteConfig: RemoteConfigObserving?
    private let appliedConfig: () -> RemoteAppConfig?
    private let deviceEncryptionKeys: DeviceEncryptionKeyManager
    private let logger: CoreEventLoggerProtocol

    private let lock = NSLock()
    private enum RuntimeState {
        case building(UUID, Task<TrUAPIHostRuntime, Error>)
        case ready(TrUAPIHostRuntime)
    }

    private var runtimeState: RuntimeState?
    private var contactsSnapshotObserver: ContactsSnapshotObserver?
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
        fundingHandler: FundingCoreEventHandling,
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
        self.fundingHandler = fundingHandler
        self.remoteConfig = remoteConfig
        self.appliedConfig = appliedConfig
        self.deviceEncryptionKeys = deviceEncryptionKeys
        self.logger = logger
    }

    deinit {
        fundingProvidersObservation?.cancel()
    }

    @MainActor
    func setPresentationView(_ view: ControllerBackedProtocol) {
        confirmationRouterFacade.setPresentationView(view)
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
    func attach(paymentsSupport: PaymentsSupport) {
        backedUpInstallation.attach(paymentsSupport.coinageService.backedUpInstallationProvider)
        let productsRouter = confirmationRouterFacade.productsRouter
        let bridge = RustPaymentsBridge(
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
            logger: logger
        )

        lock.lock()
        defer { lock.unlock() }

        guard paymentsBridge == nil else { return }
        paymentsBridge = bridge
        if case let .ready(runtime) = runtimeState {
            bridge.install(on: runtime)
        }
    }

    /// Builds the runtime now, off the caller's thread, rather than on first
    /// use: the core resumes the funding sessions a provider was still working
    /// on when it starts. Called once, after the worker manager and payments
    /// are attached.
    func setup() async throws -> TrUAPIHostRuntime {
        try await sharedRuntime()
    }

    func sharedRuntime() async throws -> TrUAPIHostRuntime {
        switch startingRuntime() {
        case let .ready(runtime):
            return runtime
        case let .building(id, task):
            do {
                let runtime = try await task.value
                finishStartup(id: id, runtime: runtime)
                return runtime
            } catch {
                finishStartup(id: id, runtime: nil)
                throw error
            }
        }
    }

    private func startingRuntime() -> RuntimeState {
        lock.lock()
        defer { lock.unlock() }

        if let runtimeState { return runtimeState }

        let state = RuntimeState.building(UUID(), Task.detached { [self] in try await buildRuntime() })
        runtimeState = state
        return state
    }

    private func finishStartup(id: UUID, runtime: TrUAPIHostRuntime?) {
        lock.lock()
        defer { lock.unlock() }

        guard case let .building(current, _) = runtimeState, current == id else { return }

        if let runtime {
            paymentsBridge?.install(on: runtime)
            runtimeState = .ready(runtime)
        } else {
            runtimeState = nil
        }
    }

    private func attachedWorkerManager() -> (any TrUAPIWorkerManaging)? {
        lock.lock()
        defer { lock.unlock() }
        return workerManager
    }

    private func buildRuntime() async throws -> TrUAPIHostRuntime {
        let secret = try entropyManager.fetchRootEntropy()
        let handedOverKey = try deviceEncryptionKeys.keyToHandOver()
        let runtimeConfig = try Self.makeRuntimeConfig(
            secret: secret,
            liteUsername: settingsManager.string(for: .username),
            databaseDirectory: Self.coreDatabaseDirectory(),
            deviceEncryptionKey: handedOverKey,
            materialsEnabled: appliedConfig()?.materialsEnabled ?? false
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
            workerManager: attachedWorkerManager(),
            backedUpInstallation: backedUpInstallation,
            encryptedStorage: TrUAPIEncryptedStorage(keychain: Keychain()),
            logger: logger
        )

        let runtime = try await TrUAPIHostRuntime(bridge: bridge, runtimeConfig: runtimeConfig)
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
        let scannerBridge = await MainActor.run {
            AppScannerHostBridge(
                routerFacade: confirmationRouterFacade,
                visibility: ProductVisibility(application: UIApplication.shared)
            )
        }
        runtime.setScanner(scannerBridge)
        // Also before any execution opens, so a product's Funding request
        // never answers unsupported. The core offers only the providers the
        // host lists: the ones `funding_config` names.
        runtime.setFunding(AppFundingHostBridge(handler: fundingHandler))
        bridge.onWorkerCrashing { [weak fundingHandler] productId in
            fundingHandler?.workerCrashing(productId: productId)
        }
        listFundingProviders(on: runtime)
        contactsSnapshotObserver = ContactsSnapshotObserver(
            dataProviderFactory: ChatContactDataProviderFactory(),
            logger: logger,
            onSnapshot: { [weak contactsBridge] contacts in
                contactsBridge?.update(contacts: contacts)
            }
        )
        try await runtime.activateLocalSession(secret: secret, liteUsername: settingsManager.string(for: .username))

        return runtime
    }
}

extension TrUAPIHostRuntimeProvider {
    /// Assemble the immutable host-wide config. Every chain fact the core uses
    /// comes from the stack this build bundles, ``TrUAPIBundledStack``.
    /// `materialsEnabled` holds for the whole launch: with false the core draws
    /// every Materials node Plain.
    static func makeRuntimeConfig(
        secret: Data,
        liteUsername: String?,
        databaseDirectory: String,
        deviceEncryptionKey: Data?,
        materialsEnabled: Bool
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
            materialsEnabled: materialsEnabled,
            localSessionSecret: secret,
            localSessionLiteUsername: liteUsername,
            deviceEncryptionKey: deviceEncryptionKey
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
