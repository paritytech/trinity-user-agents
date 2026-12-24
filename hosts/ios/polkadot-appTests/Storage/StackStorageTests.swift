import Coinage
import CoreData
import Foundation
import Keystore_iOS
import Operation_iOS
import Products
import TrUAPIHost
import Testing

@testable import polkadot_app

/// The bundled stack's literals are the paths and keys installed apps already use. A change to one of them loses the
/// person's data.
struct StackStorageTests {
    private static let bundled = StackStorage(name: nil)
    private static let imported = StackStorage(name: "stack-0123456789abcdef0123456789abcdef")
    private static let other = StackStorage(name: "stack-fedcba9876543210fedcba9876543210")

    private let product: ProductId

    init() throws {
        product = try ProductId("product.dot")
    }

    // MARK: Files

    @Test("the bundled stack's files stay where installed apps have them")
    func bundledPaths() throws {
        let support = URL.applicationSupportDirectory.path
        let group = SharedContainerGroup.containerURL.path

        #expect(Self.bundled.coreDataDirectory.path == "\(group)/CoreData")
        #expect(UserStorageParams.storageURL.path == "\(group)/CoreData/UserDataModel_v3.sqlite")
        #expect(SubstrateStorageParams.storageURL.path == "\(group)/CoreData/SubstrateDataModel_v3.sqlite")
        #expect(try TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: Self.bundled) == "\(support)/truapi")
        #expect(uploads(Self.bundled)?.fileURL(for: "photo").path == "\(support)/ChatUploads/photo")
        #expect(AttachmentStore.uploads()?.fileURL(for: "photo").path == "\(support)/ChatUploads/photo")
        #expect(AttachmentStore.dowloads()?.fileURL(for: "photo").path == "\(support)/ChatDownloads/photo")
    }

    @Test("another stack's files are under its own directory")
    func importedPaths() throws {
        let name = try #require(Self.imported.name)
        let support = URL.applicationSupportDirectory.appendingPathComponent("Stacks/\(name)")
        defer { try? FileManager.default.removeItem(at: support) }

        #expect(
            Self.imported.coreDataDirectory.path
                == SharedContainerGroup.containerURL.path + "/Stacks/\(name)/CoreData"
        )
        #expect(
            try TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: Self.imported) == "\(support.path)/truapi"
        )
        #expect(uploads(Self.imported)?.fileURL(for: "photo").path == "\(support.path)/ChatUploads/photo")
    }

    @Test("a product script of one stack is not read on another")
    func productScripts() throws {
        let container = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: container) }
        let importedSupport = Self.imported.directory(in: container)

        for (support, script) in [(container, "bundled"), (importedSupport, "imported")] {
            try FileChatScriptStorage(applicationSupport: support).saveScript(productId: product, content: script)
        }

        #expect(FileChatScriptStorage(applicationSupport: container).loadScript(productId: product) == "bundled")
        #expect(
            FileChatScriptStorage(applicationSupport: importedSupport).loadScript(productId: product)
                == "imported"
        )
    }

    // MARK: Databases

    @Test("the coinage installation, which scopes the coin counters, is not in another stack's database")
    func userDatabases() async throws {
        let stacks = [Self.imported, Self.other]
        let facades = stacks.map(UserDataStorageFacade.init(stack:))
        defer { stacks.forEach(removeCoreData) }

        try await facades[0].databaseService.performWrite { context in
            let installation = CDCurrentInstallation(context: context)
            installation.identifier = "only here"
        }

        #expect(try await installations(in: facades[0]) == 1)
        #expect(try await installations(in: facades[1]) == 0)
        try facades.forEach { try $0.databaseService.close() }
    }

    @Test("history timestamps of the bundled stack keep the bundle identifiers, and another stack has its own")
    func historyTargets() throws {
        let root = AppConfig.Brand.bundleRoot
        let name = try #require(Self.imported.name)

        #expect(
            UserStorageParams.historyTrackingTargets(for: Self.bundled)
                == [root, "\(root).NotificationServiceExtension"]
        )
        #expect(
            UserStorageParams.historyTrackingTargets(for: Self.imported)
                == ["\(name).\(root)", "\(name).\(root).NotificationServiceExtension"]
        )
    }

    // MARK: Settings

    @Test("a stack's settings are its own, and the bundled stack's keep their keys")
    func stackSettings() {
        let base = InMemorySettingsManager()
        let settings = [Self.bundled, Self.imported, Self.other].map {
            StackSettingsManager(settingsManager: base, stack: $0)
        }

        settings[0].set(value: "alice", for: SettingsKey.username.rawValue)
        settings[1].set(value: "bob", for: SettingsKey.username.rawValue)
        settings[1].set(value: true, for: "welcome-v3:extension")

        #expect(base.string(for: "username.v3") == "alice")
        #expect(settings.map { $0.string(for: SettingsKey.username.rawValue) } == ["alice", "bob", nil])
        #expect(settings.map { $0.bool(for: "welcome-v3:extension") } == [nil, true, nil])
    }

    @Test("a shared setting has one value for every stack")
    func sharedSettings() {
        let base = InMemorySettingsManager()
        let imported = StackSettingsManager(settingsManager: base, stack: Self.imported)

        imported.set(value: "EUR", for: SettingsKey.selectedCurrencyCode.rawValue)

        #expect(base.string(for: SettingsKey.selectedCurrencyCode.rawValue) == "EUR")
    }

    @Test("a stack's content hashes are its own")
    func contentHashes() {
        let suites = [Self.imported, Self.other].map { $0.key(ContentHashCache.suiteName) }
        let caches = suites.map(ContentHashCache.init(suiteName:))
        defer { caches.forEach { $0.clearAll() } }

        caches[0].putContentHash(name: "product.dot", hash: "hash")

        #expect(Self.bundled.key(ContentHashCache.suiteName) == "io.products.dotns.cache")
        #expect(caches.map { $0.getContentHash(name: "product.dot") } == ["hash", nil])
        #expect(caches.map { $0.allContentHashes() } == [["hash"], []])
    }

    // MARK: App group

    @Test("each stack has its own device key and installation status")
    func appGroupStores() throws {
        try withDefaults { defaults in
            defaults.set("installed", forKey: "deviceEncryptId.v3")
            let bundledId = DeviceEncryptionStorage(userDefaults: defaults, stack: Self.bundled).deviceEncryptId
            let importedId = DeviceEncryptionStorage(userDefaults: defaults, stack: Self.imported).deviceEncryptId

            #expect(bundledId == "installed")
            #expect(importedId != "installed")
            #expect(DeviceEncryptionStorage(userDefaults: defaults, stack: Self.imported).deviceEncryptId == importedId)

            let statuses = [Self.bundled, Self.imported].map {
                InstallationStatusStore(userDefaults: defaults, stack: $0, logger: StubLogger())
            }
            statuses[1].save(.unreadable)

            #expect(statuses.map(\.status) == [nil, .unreadable])
            statuses[0].save(.active)
            #expect(defaults.data(forKey: "installationStatus.v3") != nil)
            #expect(statuses.map(\.status) == [.active, .unreadable])
        }
    }

    @Test("the seed's id is the same for every stack")
    func installationKeyId() {
        #expect(SettingsKey.installationKeyId.isSharedByStacks)
    }

    @Test("the extension reads the stack the app published, and the bundled one before any")
    func runningStack() throws {
        try withDefaults { defaults in
            #expect(StackStorage.running(in: defaults) == Self.bundled)

            Self.imported.publishAsRunning(in: defaults)
            #expect(StackStorage.running(in: defaults) == Self.imported)

            Self.bundled.publishAsRunning(in: defaults)
            #expect(StackStorage.running(in: defaults) == Self.bundled)
        }
    }

    // MARK: Keychain

    @Test("two stacks keep a top-up secret each for the same product payment")
    func topUpSecrets() throws {
        let keychain = InMemoryKeychain()
        let stores = [Self.bundled, Self.imported].map {
            IncomingPaymentKeychainSecretStore(keychain: keychain, stack: $0, logger: StubLogger())
        }
        let groupId = "top up:product.dot:1"
        let bundledSecret = IncomingPaymentSourceDescriptor.privateKey(secretKey: Data([1]))

        try stores[0].save(groupId: groupId, descriptor: bundledSecret)
        try stores[1].save(groupId: groupId, descriptor: .privateKey(secretKey: Data([2])))
        stores[1].remove(groupId: groupId)

        #expect(try stores[0].fetch(groupId: groupId) == bundledSecret)
        #expect(try stores[1].fetch(groupId: groupId) == nil)
        #expect(try keychain.checkKey(for: "topUpSource.\(groupId)"))
    }

    @Test("two stacks keep the core's secrets apart")
    func coreSecrets() throws {
        let keychain = InMemoryKeychain()
        let storages = [Self.bundled, Self.imported].map { TrUAPIEncryptedStorage(keychain: keychain, stack: $0) }

        try storages[0].write(key: Data([1]), value: Data([0xAA]))

        #expect(try storages.map { try $0.read(key: Data([1])) } == [Data([0xAA]), nil])
        #expect(try keychain.checkKey(for: "truapi.encrypted.01"))
    }

    // MARK: Core and product storage

    @Test("two stacks keep the core's and a product's storage apart")
    func hostStorage() throws {
        try withDefaults { defaults in
            for makeStorage in [
                { TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults, stack: $0) },
                { stack in
                    TrUAPILocalStorage.createProductLocalStorage(
                        productId: product,
                        defaults: defaults,
                        stack: stack
                    )
                }
            ] as [(StackStorage) -> TrUAPILocalStorage] {
                let storages = [Self.bundled, Self.imported].map(makeStorage)
                try storages[0].write(key: "key", value: Data([1]))

                #expect(try storages[0].read(key: "key") == Data([1]))
                #expect(try storages[1].read(key: "key") == nil)
            }

            #expect(defaults.data(forKey: "io.polkadotapp.truapi.core.key") == Data([1]))
            #expect(defaults.data(forKey: "io.polkadotapp.truapi.product.store.product.dot.key") == Data([1]))
        }
    }

    // MARK: Products' web storage and reminders

    @Test("the bundled stack's products use the default web store, and each other stack has a fixed one")
    func webStorage() {
        #expect(Self.bundled.websiteDataStoreId == nil)
        #expect(Self.imported.websiteDataStoreId != nil)
        #expect(Self.imported.websiteDataStoreId != Self.other.websiteDataStoreId)
        #expect(Self.imported.websiteDataStoreId == StackStorage(name: Self.imported.name).websiteDataStoreId)
    }

    @Test("a game reminder of one stack does not cancel another's")
    func gameReminders() {
        let identifiers = [Self.bundled, Self.imported].map {
            GameReminderStorageKeys.product(product, stack: $0).notificationIdentifier
        }

        #expect(identifiers[0] == "product_game_start.product.dot")
        #expect(identifiers[1] != identifiers[0])
    }

    // MARK: Factory reset

    #if TESTNET_FEATURE
        @Test("the reset deletes every stack's files but the running one's and the app's own")
        func erasesOtherStacks() throws {
            let container = temporaryDirectory()
            defer { try? FileManager.default.removeItem(at: container) }
            let eraser = StackDataEraser(containers: [.init(url: container, bundledDirectories: ["truapi"])])
            let truapi = [Self.bundled, Self.imported, Self.other].map {
                $0.directory(in: container).appendingPathComponent("truapi")
            }
            let logs = container.appendingPathComponent("Logs")
            for directory in truapi + [logs] {
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            }
            let present = { (truapi + [logs]).map { FileManager.default.fileExists(atPath: $0.path) } }

            #expect(Set(StackDataEraser.named(in: container).map(\.name)) == [Self.imported.name, Self.other.name])
            #expect(eraser.eraseFiles(except: Self.bundled).isEmpty)
            #expect(present() == [true, false, false, true])

            try FileManager.default.createDirectory(at: truapi[1], withIntermediateDirectories: true)
            #expect(eraser.eraseFiles(except: Self.imported).isEmpty)
            #expect(present() == [false, true, false, true])
        }
    #endif
}

private extension StackStorageTests {
    func uploads(_ stack: StackStorage) -> AttachmentStoring? {
        AttachmentStore.attachmentsInDocument(directory: "ChatUploads", stack: stack)
    }

    func temporaryDirectory() -> URL {
        FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
    }

    func removeCoreData(_ stack: StackStorage) {
        try? FileManager.default.removeItem(at: stack.directory(in: SharedContainerGroup.containerURL))
    }

    func installations(in facade: UserDataStorageFacade) async throws -> Int {
        try await facade.databaseService.performRead { context in
            try context.count(for: CDCurrentInstallation.fetchRequest())
        }
    }

    func withDefaults(_ body: (UserDefaults) throws -> Void) throws {
        let suiteName = UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suiteName))
        defer { defaults.removePersistentDomain(forName: suiteName) }
        try body(defaults)
    }
}
