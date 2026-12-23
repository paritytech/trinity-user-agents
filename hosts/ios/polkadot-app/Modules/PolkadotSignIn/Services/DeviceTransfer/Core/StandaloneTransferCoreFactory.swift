import ChainRegistry
import Foundation
import Foundation_iOS
import FoundationExt
import KeyDerivation
import Keystore_iOS
import TrUAPIHost

/// Builds a core for a transfer screen that opens before any dashboard: it signs in and stores data, but runs no
/// products and answers no prompts.
struct StandaloneTransferCoreFactory {
    let logger: CoreEventLoggerProtocol
    var chainRegistry: ChainRegistryProtocol = ChainRegistryFacade.sharedRegistry
    var entropyManager: RootEntropyManaging = RootEntropyManager.shared
    var settingsManager: SettingsManagerProtocol = SettingsManager.shared
    var deviceEncryptionKeys: DeviceEncryptionKeyManager = .shared

    func makeCore(installationStatus: TrUAPIInstallationStatus) throws -> DeviceTransferCore {
        let handedOverKey = try deviceEncryptionKeys.keyToHandOver()
        let connections = TrUAPIV2SpecConnectionPool(
            chainRegistry: chainRegistry,
            applicationHandler: ApplicationHandler(),
            dateProvider: NowDateProvider()
        )
        let bridge = makeBridge(connections: connections)
        let runtime = try TrUAPIHostRuntime(
            bridge: bridge,
            runtimeConfig: makeConfig(installationStatus: installationStatus, deviceEncryptionKey: handedOverKey),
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
        installationStatus: TrUAPIInstallationStatus,
        deviceEncryptionKey: Data?
    ) throws -> HostRuntimeConfig {
        try TrUAPIHostRuntimeProvider.makeRuntimeConfig(
            session: .init(
                secret: entropyManager.fetchRootEntropy(),
                liteUsername: settingsManager.string(for: .username),
                deviceEncryptionKey: deviceEncryptionKey
            ),
            databaseDirectory: TrUAPIHostRuntimeProvider.coreDatabaseDirectory(),
            installationStatus: installationStatus,
            materialsEnabled: false,
            launchServices: TrUAPIBundledStack.openedServices?.services
        )
    }

    /// The backed-up installation stays unattached: the core asks for it only once this phone is active. Its
    /// transactions settle on the dashboard's runtime, so pending work starts no recovery run.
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
