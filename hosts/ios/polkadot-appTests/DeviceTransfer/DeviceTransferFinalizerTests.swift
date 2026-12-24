@testable import polkadot_app
import Coinage
import Foundation
import FoundationExt
import Keystore_iOS
import os
import Testing

@Suite(.timeLimit(.minutes(1)))
struct DeviceTransferFinalizerTests {
    private let store = MockStatementStore()
    private let storageFacade = UserDataStorageTestFacade()
    private let processedStore: DeviceTransferProcessedCoreDataStore
    private let installations: CoinageInstallationCoreDataRepository
    private let checkpointStore = DeviceTransferCheckpointStore(settingsManager: InMemorySettingsManager())
    private let request = DeviceTransferRequest(
        requestId: "request",
        deviceModel: "iPhone 17 Pro",
        operatingSystem: "iOS 26.1",
        createdAt: 1_700_000_000_000
    )
    private let oldPhoneId = Data(repeating: 0x01, count: 32)
    private let newPhoneId = Data(repeating: 0x02, count: 32)

    init() {
        processedStore = DeviceTransferProcessedCoreDataStore(storageFacade: storageFacade)
        installations = CoinageInstallationCoreDataRepository(storageFacade: storageFacade)
        checkpointStore.save(5_000, senderInstallationId: oldPhoneId)
    }

    @Test("Finalize makes the new phone active and the old one inactive, then drops the transfer's leftovers")
    func finalizeHandsOverActiveStatus() async throws {
        let dates = MockDateProvider()
        let oldPhone = makeInstallationService(installationId: oldPhoneId, dates: dates)
        await oldPhone.setup(configuration: configuration())
        _ = await status(of: oldPhone) { $0 == .active }
        await dates.advance(by: 10)
        let newPhone = makeInstallationService(installationId: newPhoneId, dates: dates)
        await newPhone.setup(configuration: configuration())
        _ = await status(of: newPhone) { $0 != .unknown }

        try await makeFinalizer(publisher: newPhone).finalize(after: request)

        #expect(await status(of: newPhone) { $0 == .active } == .active)
        let oldPhoneStatus = await status(of: oldPhone) { $0 != .active }
        guard case let .inactive(record) = oldPhoneStatus else {
            Issue.record("Expected the old phone inactive, got \(String(describing: oldPhoneStatus))")
            return
        }
        #expect(record.installationId == newPhoneId)
        #expect(try await processedStore.processedRequestIds(among: [request.requestId]) == [request.requestId])
        #expect(checkpointStore.checkpoint(for: oldPhoneId) == nil)
    }

    @Test("A publish that fails at first is retried until it lands")
    func failedPublishIsRetried() async throws {
        let publisher = ScriptedPublisher(failures: Array(repeating: URLError(.timedOut), count: 2))

        try await makeFinalizer(publisher: publisher).finalize(after: request)

        #expect(publisher.attempts == 3)
        #expect(checkpointStore.checkpoint(for: oldPhoneId) == nil)
    }

    @Test("Finalize has the old phone's coinage scanned again from index 0 and offered for confirmation")
    func finalizeResetsCoinageScans() async throws {
        let oldPhone = try CoinageInstallationId(value: oldPhoneId)
        try await installations.addPrevious([oldPhone])
        try await installations.updateCoinScanNextIndex(2_000, for: oldPhone)
        try await installations.updateVoucherScanNextIndex(2_000, for: oldPhone)
        try await installations.markInitialScanCompleted(oldPhone)
        try await installations.markAllUserConfirmed()

        try await makeFinalizer(publisher: ScriptedPublisher(failures: [])).finalize(after: request)

        let previous = try #require(try await installations.getPrevious().first { $0.id == oldPhone })
        #expect(previous.coinScanNextIndex == 0)
        #expect(previous.voucherScanNextIndex == 0)
        #expect(!previous.initialScanCompleted)
        #expect(!previous.isUserConfirmedCompletion)
    }

    @Test("Activating without transfer publishes, rescans the other phone's coinage and drops the checkpoint")
    func activationResetsScansAndCheckpoint() async throws {
        let oldPhone = try CoinageInstallationId(value: oldPhoneId)
        try await installations.addPrevious([oldPhone])
        try await installations.updateCoinScanNextIndex(2_000, for: oldPhone)
        try await installations.markInitialScanCompleted(oldPhone)
        let publisher = ScriptedPublisher(failures: [])

        try await makeFinalizer(publisher: publisher).activateWithoutTransfer()

        let previous = try #require(try await installations.getPrevious().first { $0.id == oldPhone })
        #expect(publisher.attempts == 1)
        #expect(previous.coinScanNextIndex == 0)
        #expect(!previous.initialScanCompleted)
        #expect(checkpointStore.checkpoint(for: oldPhoneId) == nil)
        #expect(try await processedStore.processedRequestIds(among: [request.requestId]).isEmpty)
    }

    @Test("A publish that keeps failing fails activation and leaves the scans and the checkpoint as they were")
    func exhaustedPublishKeepsScans() async throws {
        let oldPhone = try CoinageInstallationId(value: oldPhoneId)
        try await installations.addPrevious([oldPhone])
        try await installations.updateCoinScanNextIndex(2_000, for: oldPhone)
        try await installations.markInitialScanCompleted(oldPhone)
        let publisher = ScriptedPublisher(failures: Array(repeating: URLError(.timedOut), count: 3))

        await #expect(throws: URLError.self) {
            try await makeFinalizer(publisher: publisher).activateWithoutTransfer()
        }

        let previous = try #require(try await installations.getPrevious().first { $0.id == oldPhone })
        #expect(previous.coinScanNextIndex == 2_000)
        #expect(previous.initialScanCompleted)
        #expect(checkpointStore.checkpoint(for: oldPhoneId) == 5_000)
    }

    @Test("A publish that keeps failing fails finalize and keeps the checkpoint and the request")
    func exhaustedPublishKeepsCheckpoint() async throws {
        let publisher = ScriptedPublisher(failures: Array(repeating: URLError(.timedOut), count: 3))

        await #expect(throws: URLError.self) {
            try await makeFinalizer(publisher: publisher).finalize(after: request)
        }

        #expect(publisher.attempts == 3)
        #expect(checkpointStore.checkpoint(for: oldPhoneId) == 5_000)
        #expect(try await processedStore.processedRequestIds(among: [request.requestId]).isEmpty)
    }

    @Test("An installation service that was never set up fails finalize without retrying")
    func unconfiguredServiceIsNotRetried() async throws {
        let publisher = ScriptedPublisher(failures: [ActiveInstallationServiceError.notConfigured])

        await #expect(throws: ActiveInstallationServiceError.self) {
            try await makeFinalizer(publisher: publisher).finalize(after: request)
        }

        #expect(publisher.attempts == 1)
    }
}

private extension DeviceTransferFinalizerTests {
    func makeFinalizer(publisher: ActiveInstallationPublishing) -> DeviceTransferFinalizer {
        DeviceTransferFinalizer(
            installationPublisher: publisher,
            processedStore: processedStore,
            checkpointStore: checkpointStore,
            installationRepository: installations,
            settings: DeviceTransferFinalizerSettings(publishRetry: ActiveInstallationPublishRetry(
                attempts: 3,
                delay: .zero
            )),
            logger: MockLogger()
        )
    }

    func makeInstallationService(installationId: Data, dates: MockDateProvider) -> ActiveInstallationService {
        ActiveInstallationService(
            keyScheduleFactory: DeviceTransferKeyScheduleFactory(
                entropyManager: FixedRootEntropyManager(entropy: Data(repeating: 0x01, count: 16))
            ),
            installationProvider: FixedInstallationProvider(installationId: installationId),
            publishSettings: ActiveInstallationPublishSettings(
                deviceInfo: DeviceSystemInfo(model: "iPhone 17 Pro", operatingSystem: "iOS 26.1"),
                dateProvider: dates
            ),
            statusStore: IgnoringInstallationStatusStore(),
            logger: MockLogger()
        )
    }

    func configuration() -> ActiveInstallationConfiguration {
        ActiveInstallationConfiguration(
            connection: store,
            signer: StubStatementSigner(accountId: Data(repeating: 0x0A, count: 32)),
            lightPerson: IncludedPersonStatusWaiter()
        )
    }

    func status(
        of service: ActiveInstallationService,
        matching predicate: @escaping (InstallationStatus) -> Bool
    ) async -> InstallationStatus? {
        do {
            for try await status in await service.statusStream where predicate(status) {
                return status
            }
        } catch {
            Issue.record("Status stream failed: \(error)")
        }
        return nil
    }
}

private struct FixedInstallationProvider: CurrentInstallationProviding {
    let installationId: Data

    func currentInstallationId() async throws -> Data {
        installationId
    }
}

private final class ScriptedPublisher: ActiveInstallationPublishing {
    private let state: OSAllocatedUnfairLock<(failures: [Error], attempts: Int)>

    init(failures: [Error]) {
        state = OSAllocatedUnfairLock(uncheckedState: (failures, 0))
    }

    var attempts: Int {
        state.withLockUnchecked { $0.attempts }
    }

    func publishSelf() async throws {
        let failure: Error? = state.withLockUnchecked { state in
            state.attempts += 1
            return state.failures.isEmpty ? nil : state.failures.removeFirst()
        }

        if let failure {
            throw failure
        }
    }
}
