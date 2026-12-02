import Foundation
import os
import TrUAPIHost
import ChainRegistry
import SubstrateSdk

/// `HostBridge` for the process-wide ``TrUAPIHostRuntime``. It has no product
/// identity: it owns the host-global core storage, host-level chain access, and
/// the answers the runtime needs before any product opens. Product-scoped
/// capabilities (navigation, permissions, notifications, product KV) live in
/// the per-execution ``RustProductExecutionBridge``; here they deny or fall to
/// the `HostBridge` protocol defaults.
///
/// Threading contract matches `HostBridge`: sync members run inline on the
/// dispatcher thread and return promptly.
final class RustHostRuntimeBridge: HostBridge, @unchecked Sendable {
    let storage: HostStorageBackend
    let coreStorage: HostCoreStorageBackend

    private let chainRegistry: ChainRegistryProtocol
    private let chainConnections: TrUAPIChainConnecting
    private let confirmationPresenter: TrUAPIConfirmationPresenting
    private let workerManager: (any TrUAPIWorkerManaging)?
    private let backedUpInstallation: TrUAPIBackedUpInstallation
    private let encryptedStorage: TrUAPIEncryptedStorage
    private let logger: CoreEventLoggerProtocol
    private weak var runtime: TrUAPIHostRuntime?
    private let crashNotice = OSAllocatedUnfairLock<(@Sendable (ProductId) -> Void)?>(initialState: nil)

    init(
        chainRegistry: ChainRegistryProtocol,
        coreStorage: TrUAPILocalStoring,
        chainConnections: TrUAPIChainConnecting,
        confirmationPresenter: TrUAPIConfirmationPresenting,
        workerManager: (any TrUAPIWorkerManaging)? = nil,
        backedUpInstallation: TrUAPIBackedUpInstallation,
        encryptedStorage: TrUAPIEncryptedStorage,
        logger: CoreEventLoggerProtocol
    ) {
        self.chainRegistry = chainRegistry
        self.chainConnections = chainConnections
        self.confirmationPresenter = confirmationPresenter
        self.workerManager = workerManager
        self.backedUpInstallation = backedUpInstallation
        self.encryptedStorage = encryptedStorage
        self.logger = logger
        self.coreStorage = CoreStorageBackend(storage: coreStorage)
        storage = EmptyHostStorageBackend()
        chainConnections.eventHandler = self
    }

    /// Attach the runtime that owns this bridge so native chain events can
    /// notify it in place. Called once, right after the runtime is built.
    func attach(_ runtime: TrUAPIHostRuntime) {
        self.runtime = runtime
    }

    func onCoreLog(marker: String, detail: String) {
        logger.logCoreLine(marker: marker, detail: detail)
    }

    func onCoreEvent(marker: String, attributes: [CoreAttribute]) {
        logger.logCoreEvent(marker: marker, attributes: attributes)
    }

    /// Demand is runtime-wide, so it arrives here rather than on a product's
    /// own bridge, and can arrive re-entrantly while a worker claim is acquired,
    /// the manager hands the transition off rather than acting on it here.
    func requestWorkerTransition(productId: ProductId, transition: WorkerTransition) {
        workerManager?.demandChanged(productId: productId, transition: transition)
    }

    /// Where a worker that keeps crashing is reported to the user. Set once
    /// the overlay that shows it exists.
    func onWorkerCrashing(_ notice: @escaping @Sendable (ProductId) -> Void) {
        crashNotice.withLock { $0 = notice }
    }

    func workerCrashing(productId: ProductId, crashes: UInt32) {
        logger.error("[truapi] \(productId)'s worker crashed \(crashes) times in a row")
        crashNotice.withLock { $0 }?(productId)
    }

    func navigateTo(url: String) async throws {
        throw HostNavigateToError.Unknown(reason: "navigation unavailable at host level: \(url)")
    }

    func devicePermission(
        product _: ProductExecutionConfig,
        request _: HostDevicePermissionRequest
    ) async throws -> TrUAPIPermissionDecision {
        .deny
    }

    func remotePermission(
        product _: ProductExecutionConfig,
        request _: RemotePermission
    ) async throws -> TrUAPIPermissionDecision {
        .deny
    }

    func chainConnect(genesisHash: Data) throws -> UInt32? {
        chainConnections.connect(genesisHash: genesisHash)
    }

    func chainSend(connectionId: UInt32, request: String) throws {
        try chainConnections.send(connectionId: connectionId, request: request)
    }

    func chainClose(connectionId: UInt32) throws {
        chainConnections.close(connectionId: connectionId)
    }

    func confirmUserAction(review: UserConfirmationReview) async throws -> Bool {
        await confirmationPresenter.confirm(review: review, from: .unnamedHost)
    }

    func confirmPermission(review: UserConfirmationReview) async throws -> TrUAPIPermissionDecision {
        await confirmationPresenter.confirmPermission(review: review, from: .unnamedHost)
    }

    func confirmPairedHostAction(host: PairingProposalMetadata, review: UserConfirmationReview) async throws -> Bool {
        await confirmationPresenter.confirm(review: review, from: PolkadotSigningRequester(pairedHost: host))
    }

    func confirmPairedHostPermission(
        host: PairingProposalMetadata,
        review: UserConfirmationReview
    ) async throws -> TrUAPIPermissionDecision {
        await confirmationPresenter.confirmPermission(review: review, from: PolkadotSigningRequester(pairedHost: host))
    }

    func featureSupported(request: HostFeatureSupportedRequest) async throws -> Bool {
        switch request {
        case let .chain(genesisHash):
            // Aligned with chain_connect: supported means the app holds a live
            // connection, not merely a registry entry.
            guard let chain = chainRegistry.getChainByGenesis(for: genesisHash.toHex()) else {
                return false
            }
            return chainRegistry.getConnection(for: chain.chainId) != nil
        case .materials:
            return false
        }
    }

    /// Recovers in-process now and schedules a background task in case the
    /// app is suspended first. A run returns by itself once nothing is live,
    /// so `false` needs no action.
    func durableWorkChanged(pending: Bool) {
        if pending {
            CoreDurableRecoveryTask.shared.runInForeground()
            CoreDurableRecoveryTask.shared.schedule()
        }
    }

    func currentInstallation() async throws -> Data {
        try await backedUpInstallation.installationId()
    }

    func encryptedStorageRead(key: Data) async throws -> Data? {
        try encryptedStorage.read(key: key)
    }

    func encryptedStorageWrite(key: Data, value: Data) async throws {
        try encryptedStorage.write(key: key, value: value)
    }

    func encryptedStorageDelete(key: Data) async throws {
        try encryptedStorage.delete(key: key)
    }

    func transactionExtensionVersions() async throws -> ExtensionVersionMap {
        try TrUAPIExtensionVersions.make(chainRegistry: chainRegistry)
    }

    func authStateChanged(state: AuthState) {
        logger.info("[truapi.auth] \(state.logMarker)")
    }
}

// MARK: - Notify-back event handlers

extension RustHostRuntimeBridge: TrUAPIChainEventHandling {
    func chainDidReceiveResponse(connectionId: UInt32, json: String) {
        runtime?.notifyChainResponse(connectionId: connectionId, json: json)
    }

    func chainDidClose(connectionId: UInt32) {
        runtime?.notifyChainClosed(connectionId: connectionId)
    }
}

private extension PolkadotSigningRequester {
    static let unnamedHost = PolkadotSigningRequester(name: "host", iconUrl: nil)

    /// What the paired host called itself when it paired; the generic label when it gave no name.
    init(pairedHost: PairingProposalMetadata) {
        self.init(
            name: pairedHost.hostName ?? Self.unnamedHost.name,
            iconUrl: pairedHost.hostIcon.flatMap(URL.init(string:))
        )
    }
}
