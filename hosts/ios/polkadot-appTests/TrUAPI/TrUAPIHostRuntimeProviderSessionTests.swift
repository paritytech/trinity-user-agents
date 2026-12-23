import Coinage
import Foundation
import Keystore_iOS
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

    /// A factory reset wipes the contact store between two sessions of one process.
    @Test
    func aDetachForgetsTheSessionsContacts() throws {
        let contacts = makeContacts()
        let provider = makeProvider(contacts: contacts)
        let product = try ProductId(Self.gameProduct)
        try attachSession(to: provider)
        contactsFactory.deliver([makeContact(username: "alice.07")])
        #expect(try contacts.bridge.contactUsernames(productId: product) == .listed(usernames: ["alice.07"]))

        provider.detach()
        contactsFactory.deliver([makeContact(username: "late.01")])

        #expect(try contacts.bridge.contactUsernames(productId: product) == .listed(usernames: []))
    }

    @Test
    func aSessionWithAnotherWalletSignsTheSameCoreInToIt() throws {
        let provider = makeProvider()
        try attachSession(to: provider)
        let core = try provider.sharedRuntime()
        let firstOwner = try core.statementRenewalOwnerKey()
        provider.detach()

        try entropyManager.createRootEntropy(Data(repeating: 0x02, count: 16))
        try attachSession(to: provider)

        #expect(try provider.sharedRuntime() === core)
        #expect(try core.statementRenewalOwnerKey() != firstOwner)
    }

    /// Otherwise a top-up the old user asked for would be credited to the next one.
    @Test
    func aSignOutFailsTheCallsWaitingForTheNextSession() async throws {
        let provider = makeProvider()
        let next = MockProductPayments()
        try attachSession(to: provider)
        provider.detach()
        let call = Task { [bridge = provider.paymentsBridge] in
            try await RustPaymentsBridgeSessionTests.Ask.topUp.send(to: bridge)
        }
        try await logger.waitForLine(containing: "waits for a Dashboard session")

        provider.signOut()
        try attachSession(to: provider, payments: next)

        await #expect(throws: CancellationError.self) {
            try await withTimeout(.hangGuard) { try await call.value }
        }
        #expect(next.calls.isEmpty)
    }

    @Test
    func theSameWalletSignsInAgainAfterASignOut() throws {
        let provider = makeProvider()
        try attachSession(to: provider)
        let owner = try provider.sharedRuntime().statementRenewalOwnerKey()
        provider.detach()

        provider.signOut()
        #expect(throws: (any Error).self) { try provider.sharedRuntime().statementRenewalOwnerKey() }

        try attachSession(to: provider)
        #expect(try provider.sharedRuntime().statementRenewalOwnerKey() == owner)
    }

    /// A factory reset erases the stored key, and contacts of the next wallet encrypt to the one in use.
    @Test
    func theEncryptionKeySurvivesARelaunchAfterAReset() throws {
        let provider = makeProvider()
        try attachSession(to: provider)
        _ = try provider.sharedRuntime()
        provider.detach()
        provider.signOut()
        defaults.removePersistentDomain(forName: suiteName)

        try attachSession(to: provider)
        let key = try provider.sharedRuntime().deviceEncryptionKey()

        let relaunchedDirectory = databaseDirectory.appendingPathComponent("relaunched", isDirectory: true)
        try FileManager.default.createDirectory(at: relaunchedDirectory, withIntermediateDirectories: true)
        let relaunched = makeProvider { relaunchedDirectory.path }
        #expect(try relaunched.sharedRuntime().deviceEncryptionKey() == key)
    }

    @Test
    func aFailedBuildIsTriedAgainByTheNextCaller() throws {
        struct NoDatabase: Error {}
        var failures = [NoDatabase()]
        let provider = makeProvider { [databaseDirectory] in
            if let failure = failures.popLast() { throw failure }
            return databaseDirectory.path
        }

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
        contacts: SessionContacts? = nil,
        databaseDirectory: (() throws -> String)? = nil
    ) -> TrUAPIHostRuntimeProvider {
        TrUAPIHostRuntimeProvider(
            chainRegistry: MockChainRegistry(),
            entropyManager: entropyManager,
            settingsManager: InMemorySettingsManager(),
            coreStorage: TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults),
            confirmationRouterFacade: ProductRoutersFacade.worker(),
            workerEngine: NoWorkerEngine(),
            fundingHandler: fundingHandler,
            appliedConfig: { nil },
            deviceEncryptionKeys: DeviceEncryptionKeyManager(
                keychain: InMemoryKeychain(),
                encryptionStorage: DeviceEncryptionStorage(userDefaults: defaults),
                runtimeProvider: { nil }
            ),
            launchServices: nil,
            stackNotices: makeStackNoticeInteractor(),
            contacts: contacts ?? makeContacts(),
            databaseDirectory: databaseDirectory ?? { [path = self.databaseDirectory.path] in path },
            logger: logger
        )
    }

    func makeContacts() -> SessionContacts {
        SessionContacts(
            bridge: AppContactsHostBridge(
                repositoryFactory: MockChatContactRepositoryFactory(),
                operationQueue: OperationQueue(),
                routerFacade: ProductRoutersFacade.worker()
            ),
            dataProviderFactory: contactsFactory,
            logger: logger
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
