import Foundation
import Keystore_iOS
import os
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The Core lives as long as the app process, until a factory reset drops it. Runs a real Core over a
/// temporary database.
@Suite(.timeLimit(.minutes(1)))
final class TrUAPIHostRuntimeProviderTests {
    private let suiteName = "io.polkadotapp.tests.core-provider.\(UUID().uuidString)"
    private let defaults: UserDefaults
    private let databaseDirectory: URL
    private let contactsFactory = MockChatContactDataProviderFactory()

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
    func everyCallerGetsTheSameCore() throws {
        let fundingHandler = RecordingFundingHandler()
        let provider = makeProvider(fundingHandler: fundingHandler)

        let first = try provider.sharedRuntime()

        #expect(try provider.sharedRuntime() === first)
        #expect(fundingHandler.attachCount == 1)
    }

    @Test
    func theCoreListsTheContactsOfTheStore() throws {
        let contacts = makeContactsBridge()
        let provider = makeProvider(contacts: contacts)
        _ = try provider.sharedRuntime()

        contactsFactory.deliver([makeContact(username: "alice.07")])

        let listed = try contacts.contactUsernames(productId: ProductId("dim2.dot"))
        #expect(listed == .listed(usernames: ["alice.07"]))
    }

    /// The funding service and the runtime hold each other, so a shut down that kept that would leak the
    /// Core of the wiped wallet, with its open database.
    @Test
    func aShutDownFreesTheCoreAndBuildsNoOther() async throws {
        let fundingService = FundingService(logger: MockLogger())
        let provider = makeProvider(fundingHandler: fundingService)
        weak var core = try provider.sharedRuntime()
        #expect(core != nil)

        await Task.detached { provider.shutDown() }.value

        #expect(core == nil)
        #expect(throws: CancellationError.self) { try provider.sharedRuntime() }
    }

    @Test
    func aFailedBuildIsTriedAgainByTheNextCaller() throws {
        struct NoDatabase: Error {}
        let fundingHandler = RecordingFundingHandler()
        let failures = OSAllocatedUnfairLock(initialState: 1)
        let path = databaseDirectory.path
        let provider = makeProvider(
            fundingHandler: fundingHandler,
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

private extension TrUAPIHostRuntimeProviderTests {
    func makeProvider(
        fundingHandler: FundingCoreEventHandling = RecordingFundingHandler(),
        contacts: AppContactsHostBridge? = nil,
        databaseDirectory: CoreDatabaseDirectoryProviding? = nil
    ) -> TrUAPIHostRuntimeProvider {
        TrUAPIHostRuntimeProvider(
            chainRegistry: MockChainRegistry(),
            entropyManager: FixedRootEntropyManager(),
            settingsManager: InMemorySettingsManager(),
            coreStorage: TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults),
            confirmationRouterFacade: ProductRoutersFacade.worker(),
            workerEngine: NoWorkerEngine(),
            fundingHandler: fundingHandler,
            payments: MockProductPayments(),
            backedUpInstallation: StubBackedUpInstallation(installation: .test),
            coreRemoteConfig: CoreRemoteConfigStore.open(storage: nil),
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
            eventCenter: MockEventCenter(),
            logger: Logger.shared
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
