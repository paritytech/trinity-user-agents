import ChainRegistry
import Foundation
import Foundation_iOS
import FoundationExt
import KeyDerivation
import Keystore_iOS
import TrUAPIHost

/// Builds a core for a transfer screen that opens before any dashboard. The core signs in and stores data, but runs
/// no products and answers no prompts.
struct StandaloneTransferCoreFactory {
    let logger: CoreEventLoggerProtocol
    var chainRegistry: ChainRegistryProtocol = ChainRegistryFacade.sharedRegistry
    var entropyManager: RootEntropyManaging = RootEntropyManager.shared
    var settingsManager: SettingsManagerProtocol = SettingsManager.shared
    var deviceEncryptionKeys: DeviceEncryptionKeyManager = .shared

    func makeCore(savedStatus: SavedInstallationStatus?) throws -> DeviceTransferCore {
        let handedOverKey = try deviceEncryptionKeys.keyToHandOver()
        let connections = TrUAPIV2SpecConnectionPool(
            chainRegistry: chainRegistry,
            applicationHandler: ApplicationHandler(),
            dateProvider: NowDateProvider()
        )
        let bridge = makeBridge(connections: connections)
        let runtime = try TrUAPIHostRuntime(
            bridge: bridge,
            runtimeConfig: makeConfig(savedStatus: savedStatus, deviceEncryptionKey: handedOverKey),
            workerEngine: IdleWorkerEngine()
        )
        bridge.attach(runtime)

        if handedOverKey != nil {
            deviceEncryptionKeys.forgetHandedOverKey()
        }
        return RuntimeTransferCore(runtime: runtime, ownedConnections: connections)
    }
}

private extension StandaloneTransferCoreFactory {
    func makeConfig(
        savedStatus: SavedInstallationStatus?,
        deviceEncryptionKey: Data?
    ) throws -> HostRuntimeConfig {
        try TrUAPIHostRuntimeProvider.makeRuntimeConfig(
            session: .init(
                secret: entropyManager.fetchRootEntropy(),
                liteUsername: settingsManager.string(for: .username),
                deviceEncryptionKey: deviceEncryptionKey
            ),
            databaseDirectory: TrUAPIHostRuntimeProvider.coreDatabaseDirectory(),
            savedStatus: savedStatus,
            materialsEnabled: false,
            launchServices: TrUAPIBundledStack.openedServices?.services
        )
    }

    /// The backed-up installation stays unattached, because the core asks for it only once this phone is active.
    /// Pending work starts no recovery run, because it settles on the dashboard's runtime.
    func makeBridge(connections: TrUAPIV2SpecConnectionPool) -> RustHostRuntimeBridge {
        RustHostRuntimeBridge(
            chainRegistry: chainRegistry,
            coreStorage: TrUAPILocalStorage.createCoreLocalStorage(),
            chainConnections: connections,
            confirmationPresenter: TrUAPIConfirmationPresenter(routerFacade: ProductRoutersFacade.sso()),
            backedUpInstallation: TrUAPIBackedUpInstallation(),
            encryptedStorage: TrUAPIEncryptedStorage(keychain: Keychain()),
            onDurableWorkPending: {},
            logger: logger
        )
    }
}

private final class IdleWorkerEngine: WorkerEngine, WorkerLaunch {
    func start(attempt _: WorkerAttempt) -> any WorkerLaunch { self }
    func stop() {}
}
