import struct TrUAPIHost.ProductId
import func TrUAPIHost.openChatStore
import CoreData
import Foundation
import MessageExchangeKit
import Operation_iOS
import Products
import SubstrateSdk
import Testing
@testable import polkadot_app

struct LeaveChatServiceTests {
    private let facade = UserDataStorageTestFacade()
    private let cleanupService = SpyAllowanceCleanupService()
    private let peerAccountId = Data(repeating: 0x01, count: 32)

    @Test func cleansUpAllowancesAfterContactIsDeleted() async throws {
        try await insertContact()
        var contactsAtCleanup: Int?
        cleanupService.onCleanup = { [self] in contactsAtCleanup = try? await contactCount() }

        try await makeService().leaveChat(.init(
            peer: .person(makeContact()),
            message: nil,
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: nil,
            roomMetadata: nil
        ))

        #expect(cleanupService.cleanupCount == 1)
        #expect(contactsAtCleanup == 0)
    }

    @Test func revokesIdentitySigningConsent() async throws {
        try await insertContact()
        try await consentStore().grant(for: peerAccountId)

        try await makeService().leaveChat(.init(
            peer: .person(makeContact()),
            message: nil,
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: nil,
            roomMetadata: nil
        ))

        #expect(try await !consentStore().hasConsent(for: peerAccountId))
    }

    @Test func leavingEndsCallWithThatPeer() async throws {
        try await insertContact()
        let callCoordinator = SpyCallCoordinator()

        try await makeService(callCoordinator: callCoordinator).leaveChat(.init(
            peer: .person(makeContact()),
            message: nil,
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: nil,
            roomMetadata: nil
        ))

        #expect(callCoordinator.endedPeers == [peerAccountId])
    }

    /// A product room leaves the device the way a chat with a person does: the room and the
    /// messages it holds go, with nothing to send since the product reads its own room list. The
    /// product goes with its last room, or its worker would boot again only to recreate the room.
    /// No person is involved, so no allowance is released.
    @Test func leavingTheLastRoomDeletesItWithItsMessagesAndTheProduct() async throws {
        try await saveProduct()
        let room = try await saveRoom(roomId)
        let message = Chat.LocalMessage.newExtensionMessage(extensionId, roomId: roomId, content: .text("hello"))
        try await messageRepository.saveOperation({ [message] }, { [] }).asyncExecute()

        try await makeService().leaveChat(room)

        #expect(try await storedRoom(roomId) == nil)
        #expect(try await storedMessages().isEmpty)
        #expect(try await storedProduct() == nil)
        #expect(cleanupService.cleanupCount == 0)
    }

    /// The room and the product go in one save: a failure between two separate writes would leave
    /// the product installed without rooms, and its worker would boot only to recreate the room.
    @Test func leavingTheLastRoomDeletesItAndTheProductInOneSave() async throws {
        try await saveProduct()
        let room = try await saveRoom(roomId)
        let writerSaves = try await WriterSaveCounter(facade: facade)

        try await makeService().leaveChat(room)

        #expect(writerSaves.count == 1)
        #expect(try await storedProduct() == nil)
    }

    /// The other rooms still need the product's worker, so the product stays installed.
    @Test func leavingOneRoomOfSeveralKeepsTheProduct() async throws {
        try await saveProduct()
        let room = try await saveRoom(roomId)
        try await saveRoom(otherRoomId)

        try await makeService().leaveChat(room)

        #expect(try await storedRoom(roomId) == nil)
        #expect(try await storedRoom(otherRoomId) != nil)
        #expect(try await storedProduct() != nil)
    }

    @Test func leavingNativeChatKeepsWorkerUntilLastImportedRoomLeaves() async throws {
        try await saveProduct()
        try await saveRoom(roomId)
        let roomless = Chat.LocalModel.newChatWithExtension(extensionId)
        try await chatRepository.saveOperation({ [roomless] }, { [] }).asyncExecute()
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let path = directory.appendingPathComponent("chat.sqlite3").path
        let provider = ProductChatStoreProvider(
            makeStore: { try RustNativeProductRoomStore(handle: openChatStore(path: path)) },
            importer: LegacyProductRoomImporter(databaseService: facade.databaseService)
        )
        let prepared = try await provider.prepare()
        #expect(try await prepared.store.roomModels(productId: extensionId).count == 1)
        let service = makeService(roomStoreProvider: provider)
        try await service.leaveChat(roomless)
        #expect(try await storedProduct() != nil)
        try await service.leaveRustRoom(productId: extensionId, roomId: roomId)
        #expect(try await storedProduct() == nil)
        try await provider.closeForReset()
    }

    /// A native product can post without a room, into a chat that has no room metadata. That chat
    /// still needs the product, or it would linger hidden once the product is gone.
    @Test func leavingTheLastRoomKeepsTheProductWhileItsRoomlessChatRemains() async throws {
        try await saveProduct()
        let room = try await saveRoom(roomId)
        let roomlessChat = Chat.LocalModel.newChatWithExtension(extensionId)
        try await chatRepository.saveOperation({ [roomlessChat] }, { [] }).asyncExecute()

        try await makeService().leaveChat(room)

        #expect(try await storedRoom(roomId) == nil)
        #expect(try await storedProduct() != nil)
    }
}

private let extensionId: ChatExtension.Id = "coinflip.paseo"
private let roomId = "game-1"
private let otherRoomId = "game-2"

private extension LeaveChatServiceTests {
    func consentStore() -> ChatSigningConsentStore {
        ChatSigningConsentStore(storageFacade: facade, dateProvider: MockDateProvider())
    }

    func makeService(
        callCoordinator: CallCoordinating = SpyCallCoordinator(),
        roomStoreProvider: ProductChatStoreProvider = .shared
    ) -> LeaveChatService {
        LeaveChatService(
            outboxService: StubChatOutboxService(),
            removalCleanupService: ChatRemovalCleanupService(
                allowanceCleanupService: cleanupService,
                signingConsentStore: consentStore(),
                notificationsCleaner: StubPushNotificationsCleaner(),
                storageFacade: facade
            ),
            callCoordinator: callCoordinator,
            storageFacade: facade,
            roomStoreProvider: roomStoreProvider
        )
    }

    func makeContact() -> Chat.Contact {
        Chat.Contact(
            accountId: peerAccountId,
            username: "peer",
            publicKey: Data(repeating: 0x02, count: 32),
            pin: nil,
            pushId: nil,
            pushToken: nil,
            voipPushToken: nil,
            peerPlatform: nil,
            lastOwnToken: nil,
            voipLastOwnToken: nil,
            chatRequest: nil,
            ownKeyId: .init(signKeyId: "//wallet//main", encryptionKeyId: "main"),
            imageData: nil,
            isBlocked: false,
            devices: [],
            pendingDevicesFanOut: false
        )
    }

    func insertContact() async throws {
        try await facade.databaseService.performWrite { [peerAccountId] context in
            let contact = CDChatContact(context: context)
            contact.identifier = peerAccountId.toHex()
            contact.username = "peer"
            contact.publicKey = Data(repeating: 0x02, count: 32)
            contact.ownSignKeyId = "//wallet//main"
        }
    }

    func contactCount() async throws -> Int {
        try await facade.databaseService.performRead { context in
            try context.count(for: CDChatContact.fetchRequest())
        }
    }

    var chatRepository: AnyDataProviderRepository<Chat.LocalModel> {
        AnyDataProviderRepository(facade.createRepository(mapper: AnyCoreDataMapper(ChatModelMapper())))
    }

    /// Orders messages in a counter of its own, since the test host has no shared storage directory.
    var messageRepository: AnyDataProviderRepository<Chat.LocalMessage> {
        let counter = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let mapper = ChatMessageEntityMapper(orderAllocator: FileChatMessageOrderAllocator(fileURL: counter))
        return AnyDataProviderRepository(facade.createRepository(mapper: AnyCoreDataMapper(mapper)))
    }

    var productRepository: AnyDataProviderRepository<Product> {
        AnyDataProviderRepository(facade.createRepository(mapper: AnyCoreDataMapper(ProductMapper())))
    }

    func saveProduct() async throws {
        let product = try Product(id: ProductId(extensionId), name: "Coinflip")
        try await productRepository.saveOperation({ [product] }, { [] }).asyncExecute()
    }

    @discardableResult
    func saveRoom(_ roomId: String) async throws -> Chat.LocalModel {
        let room = Chat.LocalModel.newChatWithRoom(
            extensionId: extensionId,
            roomId: roomId,
            roomMetadata: Chat.RoomMetadata(chatRelativeId: roomId, name: "Coinflip", icon: nil)
        )
        try await chatRepository.saveOperation({ [room] }, { [] }).asyncExecute()
        return room
    }

    func storedRoom(_ roomId: String) async throws -> Chat.LocalModel? {
        let chatId = Chat.Id.chatExtension(extensionId, roomId: roomId)
        return try await chatRepository
            .fetchOperation(by: { chatId.rawRepresentation }, options: RepositoryFetchOptions())
            .asyncExecute()
    }

    func storedMessages() async throws -> [Chat.LocalMessage] {
        try await messageRepository.fetchAllOperation(with: RepositoryFetchOptions()).asyncExecute()
    }

    func storedProduct() async throws -> Product? {
        try await productRepository
            .fetchOperation(by: { extensionId }, options: RepositoryFetchOptions())
            .asyncExecute()
    }
}

/// Counts the saves of the facade's writer context from creation on.
private final class WriterSaveCounter: @unchecked Sendable {
    private let lock = NSLock()
    private var saves = 0
    private var observer: NSObjectProtocol?

    var count: Int {
        lock.withLock { saves }
    }

    init(facade: StorageFacadeProtocol) async throws {
        let writer = try await facade.databaseService.performWrite { context in context }

        observer = NotificationCenter.default.addObserver(
            forName: .NSManagedObjectContextDidSave,
            object: writer,
            queue: nil
        ) { [weak self] _ in
            self?.recordSave()
        }
    }

    deinit {
        observer.map(NotificationCenter.default.removeObserver)
    }

    private func recordSave() {
        lock.withLock { saves += 1 }
    }
}
