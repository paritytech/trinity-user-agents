import Coinage
import Foundation
import Keystore_iOS
import os
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import SubstrateSdk
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The Core outlives Dashboard sessions, so what one session leaves behind must neither break the
/// next one nor leak into it. Runs a real Core over a temporary database.
@Suite(.timeLimit(.minutes(1)))
final class TrUAPIHostRuntimeProviderSessionTests {
    private static let gameProduct = "dim2.dot"

    private let suiteName = "io.polkadotapp.tests.core-sessions.\(UUID().uuidString)"
    private let defaults: UserDefaults
    private let databaseDirectory: URL
    private let logger = RecordingLogger()
    private let entropyManager = FixedRootEntropyManager()
    private let contactsFactory = MockChatContactDataProviderFactory()
    private let fundingHandler = RecordingFundingHandler()

    init() throws {
        defaults = try #require(UserDefaults(suiteName: suiteName))
        databaseDirectory = FileManager.default.temporaryDirectory
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: databaseDirectory, withIntermediateDirectories: true)
    }

    deinit {
        defaults.removePersistentDomain(forName: suiteName)
        try? FileManager.default.removeItem(at: databaseDirectory)
    }

    @Test
    func theNextSessionGetsTheSameCore() throws {
        let provider = makeProvider()

        try attachSession(to: provider)
        let first = try provider.sharedRuntime()
        provider.detach()
        try attachSession(to: provider)

        #expect(try provider.sharedRuntime() === first)
        #expect(fundingHandler.attachCount == 1)
    }

    @Test
    func aPaymentCallAfterADetachWaitsForTheNextSession() async throws {
        let provider = makeProvider()
        let first = MockProductPayments()
        let second = MockProductPayments()
        try attachSession(to: provider, payments: first)
        provider.detach()

        let call = Task { [bridge = provider.paymentsBridge] in
            try await RustPaymentsBridgeSessionTests.Ask.followBalance.send(to: bridge)
        }
        defer { call.cancel() }
        try await logger.waitForLine(containing: "waits for a Dashboard session")
        try attachSession(to: provider, payments: second)

        #expect(try await second.nextCall() == .followBalance)
        #expect(first.calls.isEmpty)
    }

    @Test
    func theCoreListsTheContactsOfTheStore() throws {
        let contacts = makeContactsBridge()
        let provider = makeProvider(contacts: contacts)
        _ = try provider.sharedRuntime()

        contactsFactory.deliver([makeContact(username: "alice.07")])

        let listed = try contacts.contactUsernames(productId: ProductId(Self.gameProduct))
        #expect(listed == .listed(usernames: ["alice.07"]))
    }

    /// Otherwise a top-up the old user asked for would be credited to the next one.
    @Test
    func aShutDownFailsTheCallsWaitingForASession() async throws {
        let provider = makeProvider()
        try attachSession(to: provider)
        provider.detach()
        let call = Task { [bridge = provider.paymentsBridge] in
            try await RustPaymentsBridgeSessionTests.Ask.topUp.send(to: bridge)
        }
        try await logger.waitForLine(containing: "waits for a Dashboard session")

        provider.shutDown()

        await #expect(throws: CancellationError.self) {
            try await withTimeout(.hangGuard) { try await call.value }
        }
    }

    /// The funding service and the runtime hold each other, so a shut down that kept that would leak the
    /// Core of the wiped wallet, with its open database.
    @Test
    func aShutDownFreesTheCoreAndBuildsNoOther() async throws {
        let provider = makeProvider(fundingHandler: FundingService(logger: MockLogger()))
        weak var core = try provider.sharedRuntime()
        #expect(core != nil)

        await Task.detached { provider.shutDown() }.value

        #expect(core == nil)
        #expect(throws: CancellationError.self) { try provider.sharedRuntime() }
    }

    @Test
    func aFailedBuildIsTriedAgainByTheNextCaller() throws {
        struct NoDatabase: Error {}
        let failures = OSAllocatedUnfairLock(initialState: 1)
        let path = databaseDirectory.path
        let provider = makeProvider(
            databaseDirectory: FixedCoreDatabaseDirectory {
                let fails = failures.withLock { left in
                    defer { left = 0 }
                    return left > 0
                }
                if fails { throw NoDatabase() }
                return path
            }
        )

        #expect(throws: NoDatabase.self) { try provider.sharedRuntime() }
        #expect(fundingHandler.attachCount == 0)

        _ = try provider.sharedRuntime()
        #expect(fundingHandler.attachCount == 1)
    }
}

private extension TrUAPIHostRuntimeProviderSessionTests {
    func attachSession(
        to provider: TrUAPIHostRuntimeProvider,
        payments: MockProductPayments = MockProductPayments()
    ) throws {
        let installation = try CoinageInstallationId(value: Data.randomOrError(of: CoinageInstallationId.sizeBytes))
        provider.attach(
            payments: payments,
            backedUpInstallation: FixedBackedUpInstallation(installation: installation)
        )
    }

    func makeProvider(
        fundingHandler: FundingCoreEventHandling? = nil,
        contacts: AppContactsHostBridge? = nil,
        databaseDirectory: CoreDatabaseDirectoryProviding? = nil
    ) -> TrUAPIHostRuntimeProvider {
        TrUAPIHostRuntimeProvider(
            chainRegistry: MockChainRegistry(),
            entropyManager: entropyManager,
            settingsManager: InMemorySettingsManager(),
            coreStorage: TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults),
            confirmationRouterFacade: ProductRoutersFacade.worker(),
            workerEngine: NoWorkerEngine(),
            fundingHandler: fundingHandler ?? self.fundingHandler,
            appliedConfig: { nil },
            deviceEncryptionKeys: DeviceEncryptionKeyManager(
                keychain: InMemoryKeychain(),
                encryptionStorage: DeviceEncryptionStorage(userDefaults: defaults),
                runtimeProvider: { nil }
            ),
            launchServices: nil,
            stackNotices: makeStackNoticeInteractor(),
            contacts: contacts ?? makeContactsBridge(),
            contactsDataProviderFactory: contactsFactory,
            databaseDirectory: databaseDirectory ?? FixedCoreDatabaseDirectory(path: self.databaseDirectory.path),
            logger: logger
        )
    }

    func makeContactsBridge() -> AppContactsHostBridge {
        AppContactsHostBridge(
            repositoryFactory: MockChatContactRepositoryFactory(),
            operationQueue: OperationQueue(),
            routerFacade: ProductRoutersFacade.worker()
        )
    }

    func makeContact(username: String) -> Chat.Contact {
        Chat.Contact(
            accountId: Data(repeating: 0xA1, count: 32),
            username: username,
            publicKey: Data(repeating: 0, count: 32),
            pin: nil,
            pushId: nil,
            pushToken: nil,
            voipPushToken: nil,
            peerPlatform: nil,
            lastOwnToken: nil,
            voipLastOwnToken: nil,
            chatRequest: nil,
            ownKeyId: Chat.Contact.Own(signKeyId: "", encryptionKeyId: ""),
            imageData: nil,
            isBlocked: false,
            devices: [],
            pendingDevicesFanOut: false,
            addedAt: nil,
            acceptedAt: nil
        )
    }
}
