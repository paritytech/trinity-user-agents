import Foundation
import Testing
import Individuality
import Operation_iOS
import SubstrateSdk
import TrUAPIHost

@testable import polkadot_app

private final class RekeyHostRepositoryFactory: PolkadotSignInHostRepositoryMaking {
    private let repository = InMemoryDataProviderRepository<PolkadotSignInHost>()

    var databaseService: CoreDataServiceProtocol {
        fatalError("Core Data not available in rekey applier tests")
    }

    func createRepository(forFilter _: NSPredicate?) -> AnyDataProviderRepository<PolkadotSignInHost> {
        AnyDataProviderRepository(repository)
    }

    func fetchAll() async throws -> [PolkadotSignInHost] {
        try await repository.fetchAllOperation(with: .init()).asyncExecute()
    }
}

private final class RekeyLocalDeviceRepositoryFactory: LocalDeviceRepositoryMaking {
    private let repository = InMemoryDataProviderRepository<Chat.LocalDevice>()

    var databaseService: CoreDataServiceProtocol {
        fatalError("Core Data not available in rekey applier tests")
    }

    func createRepository(forFilter _: NSPredicate?) -> AnyDataProviderRepository<Chat.LocalDevice> {
        AnyDataProviderRepository(repository)
    }

    func fetchAll() async throws -> [Chat.LocalDevice] {
        try await repository.fetchAllOperation(with: .init()).asyncExecute()
    }
}

private final class RecordingDeviceMessageBroadcaster: DeviceMessageBroadcasting, @unchecked Sendable {
    enum Broadcast: Equatable {
        case added(statementAccountId: Data, encryptionPublicKey: Data)
        case removed(statementAccountId: Data)
    }

    private(set) var broadcasts: [Broadcast] = []

    func broadcastDeviceAdded(statementAccountId: Data, encryptionPublicKey: Data) async throws {
        broadcasts.append(.added(statementAccountId: statementAccountId, encryptionPublicKey: encryptionPublicKey))
    }

    func broadcastDeviceRemoved(statementAccountId: Data) async throws {
        broadcasts.append(.removed(statementAccountId: statementAccountId))
    }
}

private final class RecordingDeviceAllowanceManager: AllowanceManaging, @unchecked Sendable {
    typealias Holder = StatementStoreAllowanceHolder

    private(set) var allocated: [StatementStoreAllowanceHolder] = []
    private(set) var releasedAccountIds: [Set<AccountId>] = []

    func allocate(
        holder: StatementStoreAllowanceHolder,
        policy _: OnExistingAllowancePolicy,
        priority _: AllowanceRecord.Priority,
        domain _: AllowanceRecord.Domain
    ) async throws {
        allocated.append(holder)
    }

    func release(with strategy: AllowanceReleaseStrategy) async throws {
        if case let .accountIds(accountIds) = strategy {
            releasedAccountIds.append(accountIds)
        }
    }
}

private struct RekeyTestHarness {
    let hostRepositoryFactory = RekeyHostRepositoryFactory()
    let localDeviceRepositoryFactory = RekeyLocalDeviceRepositoryFactory()
    let broadcaster = RecordingDeviceMessageBroadcaster()
    let sssManager = RecordingDeviceAllowanceManager()
    let createdAt = Date(timeIntervalSince1970: 1_800_000_000)
    let host = PolkadotSignInHost(
        accountId: Data(repeating: 0x01, count: 32),
        publicKey: Data(repeating: 0x02, count: 32),
        name: "TestHost",
        iconUrl: nil
    )
    let device = PairedSsoPeer(
        statementAccountId: Data(repeating: 0x05, count: 32),
        encryptionPublicKey: Data(repeating: 0x06, count: 32)
    )

    var applier: SSORekeyApplier {
        SSORekeyApplier(
            sssManager: sssManager,
            hostRepositoryFactory: hostRepositoryFactory,
            localDeviceRepositoryFactory: localDeviceRepositoryFactory,
            deviceMessageBroadcaster: broadcaster,
            logger: MockLogger()
        )
    }

    func localDevice(statementAccountId: Data, encryptionPublicKey: Data) -> Chat.LocalDevice {
        Chat.LocalDevice(
            statementAccountId: statementAccountId,
            encryptionPublicKey: encryptionPublicKey,
            hostName: "TestHost",
            createdAt: createdAt,
            hostVersion: "1.0",
            osType: "web",
            osVersion: nil
        )
    }

    func seed() async throws {
        try await hostRepositoryFactory.createRepository(forFilter: nil)
            .saveOperation({ [host] }, { [] })
            .asyncExecute()
        let device = localDevice(statementAccountId: host.accountId, encryptionPublicKey: host.publicKey)
        try await localDeviceRepositoryFactory.createRepository(forFilter: nil)
            .saveOperation({ [device] }, { [] })
            .asyncExecute()
    }
}

@Suite("SSORekeyApplier Tests")
struct SSORekeyApplierTests {
    /// The host is served and synced on its new keys only, and contacts stop fanning out to the old ones.
    @Test("applyRekey moves the host and its local device to the new keys and tells contacts")
    func applierMovesHostAndDevice() async throws {
        let harness = RekeyTestHarness()
        try await harness.seed()

        await harness.applier.applyRekey(from: harness.host, to: harness.device)

        let hosts = try await harness.hostRepositoryFactory.fetchAll()
        #expect(hosts.map(\.accountId) == [harness.device.statementAccountId])
        #expect(hosts.map(\.publicKey) == [harness.device.encryptionPublicKey])
        #expect(hosts.map(\.name) == [harness.host.name])
        #expect(try await harness.localDeviceRepositoryFactory.fetchAll() == [
            harness.localDevice(
                statementAccountId: harness.device.statementAccountId,
                encryptionPublicKey: harness.device.encryptionPublicKey
            )
        ])
        #expect(harness.broadcaster.broadcasts == [
            .removed(statementAccountId: harness.host.accountId),
            .added(
                statementAccountId: harness.device.statementAccountId,
                encryptionPublicKey: harness.device.encryptionPublicKey
            )
        ])
    }

    /// The core registers the new keys' allowance for one period only, and this app renews device allowances.
    @Test("applyRekey moves the device allowance to the new keys")
    func applierMovesAllowance() async throws {
        let harness = RekeyTestHarness()
        try await harness.seed()

        await harness.applier.applyRekey(from: harness.host, to: harness.device)

        #expect(harness.sssManager.allocated == [.remote(accountId: harness.device.statementAccountId)])
        #expect(harness.sssManager.releasedAccountIds == [[harness.host.accountId]])
    }

    /// The core reports a change both as the answer's outcome and when the same change is sent again;
    /// the second must not tell contacts twice.
    @Test("applyRekey leaves a host already moved as it is")
    func applierIsIdempotent() async throws {
        let harness = RekeyTestHarness()
        try await harness.seed()

        await harness.applier.applyRekey(from: harness.host, to: harness.device)
        await harness.applier.applyRekey(from: harness.host, to: harness.device)

        #expect(try await harness.hostRepositoryFactory.fetchAll().map(\.accountId) == [
            harness.device.statementAccountId
        ])
        #expect(harness.broadcaster.broadcasts == [
            .removed(statementAccountId: harness.host.accountId),
            .added(
                statementAccountId: harness.device.statementAccountId,
                encryptionPublicKey: harness.device.encryptionPublicKey
            )
        ])
    }
}
