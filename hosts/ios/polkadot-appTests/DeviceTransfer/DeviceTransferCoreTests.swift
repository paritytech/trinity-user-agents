@testable import polkadot_app
import Foundation
import Keystore_iOS
import SubstrateSdk
import Testing
import TrUAPIHost
import UIKitExt

@Suite(.timeLimit(.minutes(1)))
final class DeviceTransferCoreTests {
    private let directory = FileManager.default.temporaryDirectory
        .appendingPathComponent("DeviceTransferCoreTests-\(UUID().uuidString)", isDirectory: true)

    init() throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }

    deinit {
        try? FileManager.default.removeItem(at: directory)
    }

    @Test("The old phone exports from the dashboard's runtime, and only once it is handing over")
    func senderExportsFromDashboardRuntime() async throws {
        let provider = try FixedRuntimeProvider(runtime: makeRuntime(savedStatus: .active))
        let core = try makeFactory(provider: provider, saved: .active).makeSenderCore()

        await #expect(throws: (any Error).self) { try await core.export(.nft) }
        core.reportHandingOver()

        #expect(try await core.export(.nft) == .nft(emptyBatch))
    }

    @Test("A phone replaced in this launch receives into the dashboard's runtime, told that it was replaced")
    func receiverReusesDashboardRuntime() async throws {
        let runtime = try makeRuntime(savedStatus: .active)
        runtime.notifyInstallationStatusChanged(status: .handingOver)
        let factory = makeFactory(provider: FixedRuntimeProvider(runtime: runtime), saved: .unreadable)

        let core = try await factory.makeReceiverCore()

        try await core.apply(.nft(emptyBatch))
        await #expect(throws: (any Error).self) { try await runtime.exportDeviceTransferData(key: .nft) }
    }

    @Test("Closing connections are reported before release, so no open request keeps the database in use")
    func releaseReportsClosedConnections() throws {
        let genesis = Data(repeating: 0xAA, count: 32)
        let registry = MockChainRegistry()
        let chain = ChainMock.makeChainModel(from: ChainMock.makeRemoteChain(name: "TestChain"), order: 0)
        registry.chainsByGenesis[genesis.toHex()] = chain
        registry.enqueueChainSockets([MockChainSocket()], for: chain.chainId)
        let connections = TrUAPIV2SpecConnectionPool(
            chainRegistry: registry,
            applicationHandler: MockApplicationHandler(),
            dateProvider: MockDateProvider()
        )
        let core = try RuntimeTransferCore(runtime: makeRuntime(savedStatus: nil), ownedConnections: connections)
        let handler = RecordingChainEventHandler()
        connections.eventHandler = handler
        let connectionId = try #require(connections.connect(genesisHash: genesis))

        core.release()

        #expect(handler.closed == [connectionId])
    }

    @Test("A released core ends its runtime while the transfer services still hold the core")
    func releaseEndsOwnedRuntime() async throws {
        let connections = makeConnections()
        weak var runtime: TrUAPIHostRuntime?
        let core: DeviceTransferCore
        do {
            let built = try makeRuntime(savedStatus: nil, connections: connections)
            runtime = built
            core = RuntimeTransferCore(runtime: built, ownedConnections: connections)
        }
        #expect(runtime != nil)

        core.release()

        #expect(runtime == nil)
        await #expect(throws: DeviceTransferCoreError.released) { try await core.apply(.nft(self.emptyBatch)) }
    }
}

private extension DeviceTransferCoreTests {
    var emptyBatch: DeviceTransferNftBatch {
        DeviceTransferNftBatch(ledger: TransferredLedger(purses: [], handoffs: []), cheques: [])
    }

    func makeFactory(provider: FixedRuntimeProvider, saved: SavedInstallationStatus) -> DeviceTransferCoreFactory {
        DeviceTransferCoreFactory(
            statusStore: FixedInstallationStatusStore(status: saved),
            logger: Logger.shared,
            dashboardRuntimeProvider: { provider }
        )
    }

    func makeConnections() -> TrUAPIV2SpecConnectionPool {
        TrUAPIV2SpecConnectionPool(
            chainRegistry: MockChainRegistry(),
            applicationHandler: MockApplicationHandler(),
            dateProvider: MockDateProvider()
        )
    }

    func makeRuntime(
        savedStatus: SavedInstallationStatus?,
        connections: TrUAPIV2SpecConnectionPool? = nil
    ) throws -> TrUAPIHostRuntime {
        let defaults = try #require(UserDefaults(suiteName: directory.lastPathComponent))
        let bridge = RustHostRuntimeBridge(
            chainRegistry: MockChainRegistry(),
            coreStorage: TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults),
            chainConnections: connections ?? makeConnections(),
            confirmationPresenter: MockConfirmationPresenter(),
            backedUpInstallation: TrUAPIBackedUpInstallation(),
            encryptedStorage: TrUAPIEncryptedStorage(keychain: InMemoryKeychain()),
            onDurableWorkPending: {},
            logger: Logger.shared
        )
        let config = try TrUAPIHostRuntimeProvider.makeRuntimeConfig(
            session: .init(secret: Data(repeating: 7, count: 32), liteUsername: nil, deviceEncryptionKey: nil),
            databaseDirectory: directory.path,
            savedStatus: savedStatus,
            materialsEnabled: false,
            launchServices: nil
        )
        let runtime = try TrUAPIHostRuntime(bridge: bridge, runtimeConfig: config, workerEngine: NoWorkerEngine())
        bridge.attach(runtime)
        return runtime
    }
}

private final class FixedRuntimeProvider: TrUAPIHostRuntimeProviding, @unchecked Sendable {
    private let runtime: TrUAPIHostRuntime

    init(runtime: TrUAPIHostRuntime) {
        self.runtime = runtime
    }

    func sharedRuntime() throws -> TrUAPIHostRuntime { runtime }
    @MainActor func setPresentationView(_: ControllerBackedProtocol) {}
    func shutdownProductWorkers() {}
    func reloadWorker(of _: ProductId) {}
}
