import Coinage
import Foundation
import Keystore_iOS
import Products
import TrUAPIHost
import Testing

@testable import polkadot_app

/// The bundled stack's literals are the paths and keys installed apps already use. A change to one of them loses the
/// person's data.
struct StackStorageTests {
    private let product: ProductId
    private let temporaryDefaults: TemporaryDefaults
    private var defaults: UserDefaults { temporaryDefaults.defaults }

    init() throws {
        product = try ProductId("product.dot")
        temporaryDefaults = try TemporaryDefaults()
    }

    // MARK: The core's name

    /// The app has to recognise every stack's keys, for instance to erase a lost wallet's username on all of them.
    @Test("the app takes the core's name of an imported stack off a key, and the bundled stack has no name")
    func coreStorageName() throws {
        var stack = try TrUAPIBundledStack.load()
        #expect(try stack.storageName() == nil)

        stack.imported = "polkadotapp://stack?url=https%3A%2F%2Fstack.example%2Ftrinity-stack.json"
        let name = try #require(try stack.storageName())
        let imported = StackStorage(name: name)

        #expect(imported.key("username.v3") != "username.v3")
        #expect(StackStorage.unscoped(imported.key("username.v3")) == "username.v3")
    }

    // MARK: Files

    @Test("the bundled stack's files stay where installed apps have them")
    func bundledPaths() throws {
        let support = URL.applicationSupportDirectory.path
        let group = SharedContainerGroup.containerURL.path

        #expect(StackStorage.bundled.coreDataDirectory.path == "\(group)/CoreData")
        #expect(UserStorageParams.storageURL.path == "\(group)/CoreData/UserDataModel_v3.sqlite")
        #expect(SubstrateStorageParams.storageURL.path == "\(group)/CoreData/SubstrateDataModel_v3.sqlite")
        #expect(try TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: .bundled) == "\(support)/truapi")
        #expect(AttachmentStore.uploads().fileURL(for: "photo").path == "\(support)/ChatUploads/photo")
        #expect(AttachmentStore.dowloads().fileURL(for: "photo").path == "\(support)/ChatDownloads/photo")
        #expect(DotNsContentStorage.directoryName == "DotNsContent")
        #expect(FileChatScriptStorage.directoryName == "Products")
    }

    @Test("another stack's files are under its own directory")
    func importedPaths() throws {
        let name = try #require(StackStorage.imported.name)
        let support = URL.applicationSupportDirectory.appendingPathComponent("Stacks/\(name)")
        defer { try? FileManager.default.removeItem(at: support) }

        #expect(
            StackStorage.imported.coreDataDirectory.path
                == SharedContainerGroup.containerURL.path + "/Stacks/\(name)/CoreData"
        )
        #expect(
            try TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: .imported) == "\(support.path)/truapi"
        )
        #expect(
            AttachmentStore.attachmentsInDocument(directory: "ChatUploads", stack: .imported)
                .fileURL(for: "photo").path == "\(support.path)/ChatUploads/photo"
        )
    }

    @Test("history timestamps of the bundled stack keep the bundle identifiers, and another stack has its own")
    func historyTargets() throws {
        let root = AppConfig.Brand.bundleRoot
        let name = try #require(StackStorage.imported.name)

        #expect(
            UserStorageParams.historyTrackingTargets(for: .bundled)
                == [root, "\(root).NotificationServiceExtension"]
        )
        #expect(
            UserStorageParams.historyTrackingTargets(for: .imported)
                == ["\(name).\(root)", "\(name).\(root).NotificationServiceExtension"]
        )
    }

    // MARK: Settings

    @Test("a stack's settings are its own, and the bundled stack's keep their keys")
    func stackSettings() {
        let base = InMemorySettingsManager()
        let settings = [StackStorage.bundled, .imported, .otherImported].map {
            StackSettingsManager(settingsManager: base, stack: $0)
        }

        settings[0].set(value: "alice", for: SettingsKey.username.rawValue)
        settings[1].set(value: "bob", for: SettingsKey.username.rawValue)
        settings[1].markWelcomeMessageSent(from: "extension")

        #expect(base.string(for: "username.v3") == "alice")
        #expect(settings.map { $0.string(for: SettingsKey.username.rawValue) } == ["alice", "bob", nil])
        #expect(settings.map { $0.hasWelcomeMessage(from: "extension") } == [false, true, false])
    }

    @Test("a stack's content hashes are its own")
    func contentHashes() {
        let caches = [StackStorage.imported, .otherImported].map(ContentHashCache.init(stack:))
        defer { caches.forEach { $0.clearAll() } }

        caches[0].putContentHash(name: "product.dot", hash: "hash")

        #expect(StackStorage.bundled.key(ContentHashCache.suiteName) == "io.products.dotns.cache")
        #expect(caches.map { $0.getContentHash(name: "product.dot") } == ["hash", nil])
        #expect(caches.map { $0.allContentHashes() } == [["hash"], []])
    }

    // MARK: App group

    @Test("each stack has its own device key and installation status")
    func appGroupStores() {
        defaults.set("installed", forKey: "deviceEncryptId.v3")
        let bundledId = DeviceEncryptionStorage(userDefaults: defaults, stack: .bundled).deviceEncryptId
        let importedId = DeviceEncryptionStorage(userDefaults: defaults, stack: .imported).deviceEncryptId

        #expect(bundledId == "installed")
        #expect(importedId != "installed")
        #expect(DeviceEncryptionStorage(userDefaults: defaults, stack: .imported).deviceEncryptId == importedId)

        let statuses = [StackStorage.bundled, .imported].map {
            InstallationStatusStore(userDefaults: defaults, stack: $0, logger: StubLogger())
        }
        statuses[1].save(.unreadable)

        #expect(statuses.map(\.status) == [nil, .unreadable])
        statuses[0].save(.active)
        #expect(defaults.data(forKey: "installationStatus.v3") != nil)
        #expect(statuses.map(\.status) == [.active, .unreadable])
    }

    @Test("the seed's id stays under the key installed apps have")
    func installationKeyId() {
        InstallationKeyIdStore(userDefaults: defaults).saveInstallationKeyId("seed")

        #expect(defaults.string(forKey: "io.polkadot.app.entropy.id.v3") == "seed")
    }

    @Test("the extension reads the stack the app published, and the bundled one before any")
    func runningStack() {
        #expect(StackStorage.running(in: defaults) == .bundled)

        StackStorage.imported.publishAsRunning(in: defaults)
        #expect(StackStorage.running(in: defaults) == .imported)

        StackStorage.bundled.publishAsRunning(in: defaults)
        #expect(StackStorage.running(in: defaults) == .bundled)
    }

    // MARK: Keychain

    @Test("two stacks keep a top-up secret each for the same product payment")
    func topUpSecrets() throws {
        let keychain = InMemoryKeychain()
        let stores = [StackStorage.bundled, .imported].map {
            IncomingPaymentKeychainSecretStore(keychain: keychain, stack: $0, logger: StubLogger())
        }
        let groupId = "top up:product.dot:1"
        let bundledSecret = IncomingPaymentSourceDescriptor.privateKey(secretKey: Data([1]))

        try stores[0].save(groupId: groupId, descriptor: bundledSecret)
        try stores[1].save(groupId: groupId, descriptor: .privateKey(secretKey: Data([2])))
        stores[1].remove(groupId: groupId)

        #expect(try stores[0].fetch(groupId: groupId) == bundledSecret)
        #expect(try stores[1].fetch(groupId: groupId) == nil)
    }

    @Test("two stacks keep the core's secrets apart")
    func coreSecrets() throws {
        let keychain = InMemoryKeychain()
        let storages = [StackStorage.bundled, .imported].map { TrUAPIEncryptedStorage(keychain: keychain, stack: $0) }

        try storages[0].write(key: Data([1]), value: Data([0xAA]))

        #expect(try storages.map { try $0.read(key: Data([1])) } == [Data([0xAA]), nil])
        #expect(try keychain.checkKey(for: "truapi.encrypted.01"))
    }

    // MARK: Core and product storage

    @Test("two stacks keep the core's and a product's storage apart")
    func hostStorage() throws {
        let coreStorages = [StackStorage.bundled, .imported].map {
            TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults, stack: $0)
        }
        let productStorages = [StackStorage.bundled, .imported].map {
            TrUAPILocalStorage.createProductLocalStorage(productId: product, defaults: defaults, stack: $0)
        }

        try coreStorages[0].write(key: "key", value: Data([1]))
        try productStorages[0].write(key: "key", value: Data([1]))

        #expect(try coreStorages.map { try $0.read(key: "key") } == [Data([1]), nil])
        #expect(try productStorages.map { try $0.read(key: "key") } == [Data([1]), nil])
        #expect(defaults.data(forKey: "io.polkadotapp.truapi.core.key") == Data([1]))
        #expect(defaults.data(forKey: "io.polkadotapp.truapi.product.store.product.dot.key") == Data([1]))
    }

    // MARK: Products' web storage and reminders

    /// WebKit finds an imported stack's web storage by this id, so another id for the same stack loses it.
    @Test("the bundled stack's products use the default web store, and each other stack has a fixed one")
    func webStorage() {
        #expect(StackStorage.bundled.websiteDataStoreId == nil)
        #expect(StackStorage.imported.websiteDataStoreId?.uuidString == "1D6AFDE7-14BD-A8BB-83E2-C77B43F9D021")
        #expect(StackStorage.otherImported.websiteDataStoreId != StackStorage.imported.websiteDataStoreId)
    }

    @Test("a game reminder of one stack does not cancel another's")
    func gameReminders() {
        let identifiers = [StackStorage.bundled, .imported].map {
            GameReminderStorageKeys.product(product, stack: $0).notificationIdentifier
        }

        #expect(identifiers[0] == "product_game_start.product.dot")
        #expect(identifiers[1] != identifiers[0])
    }
}
