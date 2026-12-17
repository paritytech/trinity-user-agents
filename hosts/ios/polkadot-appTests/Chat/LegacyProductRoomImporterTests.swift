import CoreData
import Foundation
import os
import Operation_iOS
import SubstrateSdk
import Testing
import TrUAPIHost
@testable import polkadot_app

@Suite("Legacy product room import")
struct LegacyProductRoomImporterTests {
    private let facade = UserDataStorageTestFacade()
    private let productId = "jollity.paseo"

    @Test("concurrent launches share an import, and a failed reset close can retry without reopening")
    @MainActor
    func concurrentPreparationAndReset() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let path = directory.appendingPathComponent("chat.sqlite3").path
        let provider = ProductChatStoreProvider(
            makeStore: { try RustNativeProductRoomStore(handle: openChatStore(path: path)) },
            importer: LegacyProductRoomImporter(databaseService: facade.databaseService)
        )
        async let headless = provider.prepare()
        let foreground = try await provider.prepare()
        let background = try await headless
        #expect(foreground.handle === background.handle)
        await #expect(throws: ProductRoomStoreError.failedToClose) {
            try await provider.closeForReset { _ in throw ProductRoomStoreError.failedToClose }
        }
        provider.reset()
        #expect(throws: ProductRoomStoreError.shuttingDown) { try provider.store() }
        try await provider.closeForReset()
        await #expect(throws: ProductRoomStoreError.shuttingDown) { try await provider.prepare() }
        try await provider.closeForReset()
        provider.reset()
        let reopened = try await provider.prepare()
        #expect(foreground.handle !== reopened.handle)
        try await provider.closeForReset()
    }

    @Test("model 61 product rooms import once, and a room with edit history stays native")
    func importsProductRooms() async throws {
        try await insertRoom(
            identifier: "1:jollity.paseo:lobby",
            productId: productId,
            roomId: "lobby",
            name: "Lobby",
            footer: .card(messageType: "footer", payload: Data([7])),
            messages: [
                (
                    id: "m1",
                    order: 1,
                    timestamp: 1_000,
                    originType: 2,
                    originKey: productId,
                    status: 0,
                    content: .text("hello"),
                    unread: true
                ),
                (
                    id: "m2",
                    order: 2,
                    timestamp: 2_000,
                    originType: 2,
                    originKey: productId,
                    status: 4,
                    content: .reply(.init(
                        messageId: "m1",
                        ownContent: .init(text: "answer", attachments: nil)
                    )),
                    unread: false
                ),
                (
                    id: "m3",
                    order: 3,
                    timestamp: 3_000,
                    originType: 2,
                    originKey: productId,
                    status: 4,
                    content: .customRendered(.init(
                        decoderId: MessageDecoderIdentifier.product.rawValue,
                        data: Data([1, 2, 3]),
                        identifier: "card",
                        alt: "A card"
                    )),
                    unread: false
                )
            ]
        )
        try await addReaction(to: "m1", order: 4)
        try await addReaction(to: "m2", order: 5)
        try await addReaction(to: "m2", order: 6, removed: true)
        try await addReaction(to: "m3", order: 7)
        try await addReaction(to: "m3", order: 8, removed: true)
        try await addReaction(to: "m3", order: 9, seen: true)
        try await insertRoom(
            identifier: "1:jollity.paseo:broken",
            productId: productId,
            roomId: "broken",
            name: "Broken",
            footer: .textInput,
            messages: [
                (
                    id: "e1",
                    order: 1,
                    timestamp: 1_000,
                    originType: 2,
                    originKey: productId,
                    status: 4,
                    content: .edited(.init(
                        messageId: "m1",
                        newContent: .init(text: "edit", attachments: nil)
                    )),
                    unread: false
                )
            ]
        )

        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("chat-import-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let path = directory.appendingPathComponent("chat.sqlite3").path
        let handle = try openChatStore(path: path)

        do {
            let importer = LegacyProductRoomImporter(databaseService: facade.databaseService)
            let report = try await importer.importAll(store: handle)
            #expect(report.ownership[ProductRoomRef(productId: productId, roomId: "lobby")] == .imported)
            #expect(report.ownership[ProductRoomRef(productId: productId, roomId: "broken")] == .blocked)

            let store = RustNativeProductRoomStore(handle: handle)
            let room = try await store.roomModel(productId: productId, roomId: "lobby")
            #expect(room?.roomMetadata?.name == "Lobby")
            #expect(room?.unreadDisplayMessageCount == 1)
            #expect(room?.hasIncomingReaction == true)
            #expect(room?.roomFooter == .card(messageType: "footer", payload: Data([7])))

            let messages = try await store.messages(
                productId: productId,
                roomId: "lobby",
                afterOrder: nil,
                limit: nil
            )
            #expect(messages.map(\.messageId) == ["m1", "m2", "m3"])
            #expect(messages[0].content == .text("hello"))
            #expect(messages[0].status == .incoming(.new))
            #expect(messages[0].reactions.first?.emoji == "❤️")
            #expect(messages[0].reactions.first?.origin == .chatExtension(productId))
            #expect(messages[1].reactions.isEmpty)
            #expect(messages[2].reactions.map(\.emoji) == ["❤️"])
            try await store.markMessagesSeen(
                productId: productId, roomId: "lobby", messageIds: [], reactionMessageIds: ["m1"]
            )
            let seen = try await store.roomModel(productId: productId, roomId: "lobby")
            #expect(seen?.hasIncomingReaction == false)
            #expect(seen?.unreadDisplayMessageCount == 1)
            guard case let .reply(reply) = messages[1].content else {
                Issue.record("expected a reply")
                return
            }
            #expect(reply.messageId == "m1")
            #expect(reply.ownContent.text == "answer")
            guard case let .customRendered(card) = messages[2].content else {
                Issue.record("expected a custom card")
                return
            }
            #expect(card.identifier == "card")
            #expect(card.data == Data([1, 2, 3]))
            #expect(card.alt == "A card")

            #expect(try await store.roomModel(productId: productId, roomId: "broken") == nil)
            let ownership = try await handle.legacyRoomOwnership(
                productId: try ProductId(productId),
                roomId: "broken"
            )
            #expect(ownership == .blocked)
            let duplicate = try? await store.placeRoom(productId: productId, roomId: "broken", name: "Another")
            #expect(duplicate != true)
            #expect(try await store.roomModel(productId: productId, roomId: "broken") == nil)

            // The second run reads ownership and imports nothing twice.
            let second = try await importer.importAll(store: handle)
            #expect(second.ownership[ProductRoomRef(productId: productId, roomId: "lobby")] == .imported)
            #expect(second.ownership[ProductRoomRef(productId: productId, roomId: "broken")] == .blocked)
            #expect(try await store.roomModel(productId: productId, roomId: "lobby") != nil)
        } catch {
            try? await handle.closeDatabase()
            throw error
        }
        try? await handle.closeDatabase()
    }
    @Test("a malformed native footer blocks the room instead of becoming a text input")
    func malformedFooterBlocksRoom() async throws {
        try await insertRoom(
            identifier: "1:jollity.paseo:footer-broken",
            productId: productId,
            roomId: "footer-broken",
            name: "Broken footer",
            footer: nil,
            rawFooter: "{not-a-footer",
            messages: []
        )
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("chat-import-footer-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let handle = try openChatStore(path: directory.appendingPathComponent("chat.sqlite3").path)
        do {
            let report = try await LegacyProductRoomImporter(databaseService: facade.databaseService)
                .importAll(store: handle)
            let ref = ProductRoomRef(productId: productId, roomId: "footer-broken")
            #expect(report.ownership[ref] == .blocked)
            let ownership = try await handle.legacyRoomOwnership(
                productId: try ProductId(productId),
                roomId: "footer-broken"
            )
            #expect(ownership == .blocked)
            #expect(try await RustNativeProductRoomStore(handle: handle)
                .roomModel(productId: productId, roomId: "footer-broken") == nil)
            // A restart keeps it read-only and refuses a Rust copy.
            let second = try await LegacyProductRoomImporter(databaseService: facade.databaseService)
                .importAll(store: handle)
            #expect(second.ownership[ref] == .blocked)
            #expect(try await RustNativeProductRoomStore(handle: handle)
                .placeRoom(productId: productId, roomId: "footer-broken", name: "Again") == false)
        } catch {
            try? await handle.closeDatabase()
            throw error
        }
        try? await handle.closeDatabase()
    }

    @Test("an import that fails transiently keeps a pending marker and imports once on retry")
    func transientFailureRetriesWithoutDuplicate() async throws {
        try await insertRoom(
            identifier: "1:jollity.paseo:recover",
            productId: productId,
            roomId: "recover",
            name: "Recover",
            footer: .textInput,
            messages: [
                (
                    id: "r1",
                    order: 1,
                    timestamp: 1_000,
                    originType: 2,
                    originKey: productId,
                    status: 4,
                    content: .text("hi"),
                    unread: false
                )
            ]
        )
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("chat-import-retry-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let path = directory.appendingPathComponent("chat.sqlite3").path
        let handle = try openChatStore(path: path)
        do {
            // A pending marker models a launch whose import failed before recovery.
            try await handle.markLegacyRoomPending(productId: try ProductId(productId), roomId: "recover")
            #expect(try await handle.legacyRoomOwnership(productId: try ProductId(productId), roomId: "recover") == .pending)
            let store = RustNativeProductRoomStore(handle: handle)
            #expect(try await store.placeRoom(productId: productId, roomId: "recover", name: "Wrong") == false)

            let report = try await LegacyProductRoomImporter(databaseService: facade.databaseService)
                .importAll(store: handle)
            let ref = ProductRoomRef(productId: productId, roomId: "recover")
            #expect(report.ownership[ref] == .imported)
            #expect(try await handle.legacyRoomOwnership(productId: try ProductId(productId), roomId: "recover") == .imported)
            #expect(try await store.messages(productId: productId, roomId: "recover", afterOrder: nil, limit: nil).map(\.messageId) == ["r1"])
            let second = try await LegacyProductRoomImporter(databaseService: facade.databaseService)
                .importAll(store: handle)
            #expect(second.ownership[ref] == .imported)
            #expect(try await store.messages(productId: productId, roomId: "recover", afterOrder: nil, limit: nil).count == 1)
        } catch {
            try? await handle.closeDatabase()
            throw error
        }
        try? await handle.closeDatabase()
    }

    @Test("a transient native read failure leaves the room read-only pending and a later launch imports once")
    func transientNativeReadRecovers() async throws {
        try await insertRoom(
            identifier: "1:jollity.paseo:transient",
            productId: productId,
            roomId: "transient",
            name: "Transient",
            footer: .textInput,
            messages: [
                (
                    id: "t1",
                    order: 1,
                    timestamp: 1_000,
                    originType: 2,
                    originKey: productId,
                    status: 4,
                    content: .text("hello"),
                    unread: false
                )
            ]
        )
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("chat-import-transient-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let handle = try openChatStore(path: directory.appendingPathComponent("chat.sqlite3").path)
        do {
            // Calls 1 and 2 enumerate rooms and product names; calls 3-5 are the
            // three bounded attempts to read the room, all failing transiently.
            let failing = FailingReadsService(base: facade.databaseService, failingCalls: [3, 4, 5])
            let first = try await LegacyProductRoomImporter(databaseService: failing).importAll(store: handle)
            let ref = ProductRoomRef(productId: productId, roomId: "transient")
            #expect(first.ownership[ref] == .pending)
            #expect(try await handle.legacyRoomOwnership(
                productId: try ProductId(productId), roomId: "transient"
            ) == .pending)
            let store = RustNativeProductRoomStore(handle: handle)
            #expect(try await store.placeRoom(productId: productId, roomId: "transient", name: "Duplicate") == false)

            let second = try await LegacyProductRoomImporter(databaseService: facade.databaseService)
                .importAll(store: handle)
            #expect(second.ownership[ref] == .imported)
            #expect(try await store.messages(productId: productId, roomId: "transient", afterOrder: nil, limit: nil).map(\.messageId) == ["t1"])
            let third = try await LegacyProductRoomImporter(databaseService: facade.databaseService)
                .importAll(store: handle)
            #expect(third.ownership[ref] == .imported)
            #expect(try await store.messages(productId: productId, roomId: "transient", afterOrder: nil, limit: nil).count == 1)
        } catch {
            try? await handle.closeDatabase()
            throw error
        }
        try? await handle.closeDatabase()
    }

    @Test("the provider routes an imported room to the store and a failed room to read-only native history")
    func providerReadOnlyRouting() async throws {
        try await insertRoom(
            identifier: "1:jollity.paseo:lobby",
            productId: productId,
            roomId: "lobby",
            name: "Lobby",
            footer: .textInput,
            messages: []
        )
        try await insertRoom(
            identifier: "1:jollity.paseo:broken",
            productId: productId,
            roomId: "broken",
            name: "Broken",
            footer: .textInput,
            messages: [
                (
                    id: "e1",
                    order: 1,
                    timestamp: 1_000,
                    originType: 2,
                    originKey: productId,
                    status: 4,
                    content: .edited(.init(
                        messageId: "m1",
                        newContent: .init(text: "edit", attachments: nil)
                    )),
                    unread: false
                )
            ]
        )
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("chat-provider-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let path = directory.appendingPathComponent("chat.sqlite3").path
        let provider = ProductChatStoreProvider(
            makeStore: { try RustNativeProductRoomStore(handle: openChatStore(path: path)) },
            importer: LegacyProductRoomImporter(databaseService: facade.databaseService)
        )
        _ = try await provider.prepare()
        let lobby = Chat.Id.chatExtension(productId, roomId: "lobby")
        let broken = Chat.Id.chatExtension(productId, roomId: "broken")
        #expect(provider.roomAccess(lobby) == .rust)
        #expect(provider.roomAccess(broken) == .readOnly)
        #expect(provider.isReadOnlyRoom(broken))
        #expect(!provider.isRustRoom(broken))
        try await provider.closeForReset()
    }

}

private extension LegacyProductRoomImporterTests {
    func addReaction(to target: String, order: Int64, removed: Bool = false, seen: Bool = false) async throws {
        let content = Chat.RemoteMessageContentV1.MessageContent.ReactionContent(messageId: target, emoji: "❤️")
        let message = Chat.LocalMessage(
            messageId: "event-\(order)",
            chatId: .chatExtension(productId, roomId: "lobby"),
            origin: .chatExtension(productId),
            creationSource: .localDevice,
            status: .incoming(seen ? .seen : .new),
            timestamp: UInt64(order * 1_000),
            content: removed ? .reactionRemoved(content) : .reacted(content),
            reactions: [], compactionId: nil, relatedMessages: []
        )
        try await facade.databaseService.performWrite { context in
            let row = try context.insertNew(CDChatMessage.self)
            try ChatMessageEntityMapper().populate(entity: row, from: message, inheritingOrder: order, using: context)
        }
    }

    func insertRoom(
        identifier: String,
        productId: String,
        roomId: String,
        name: String,
        footer: Chat.RoomFooter?,
        rawFooter: String? = nil,
        messages: [(
            id: String,
            order: Int64,
            timestamp: Int64,
            originType: Int16,
            originKey: String?,
            status: Int16,
            content: Chat.LocalMessage.Content,
            unread: Bool
        )]
    ) async throws {
        let footerValue = try rawFooter ?? footer?.storedValue
        try await facade.databaseService.performWrite { context in
            let chat: CDChat = try context.insertNew(CDChat.self)
            chat.identifier = identifier
            chat.chatType = Int16(Chat.Id.ChatType.chatExtension.rawValue)
            chat.chatTypeContext = productId
            chat.createdAt = Date(timeIntervalSince1970: 1)
            chat.footer = footerValue

            let metadata: CDChatRoomMetadata = try context.insertNew(CDChatRoomMetadata.self)
            metadata.chatRelativeId = roomId
            metadata.name = name
            chat.roomMetadata = metadata

            for message in messages {
                let entity: CDChatMessage = try context.insertNew(CDChatMessage.self)
                entity.messageId = message.id
                entity.order = message.order
                entity.timestamp = message.timestamp
                entity.originType = message.originType
                entity.originKey = message.originKey
                entity.status = message.status
                entity.contentType = Int16(message.content.contentType.rawValue)
                entity.contentKey = message.content.contentKey
                entity.groupingId = message.id
                let content: CDMessageContent = try context.insertNew(CDMessageContent.self)
                content.data = try message.content.scaleEncoded()
                entity.content = content
                entity.chat = chat

                if message.unread {
                    let unread: CDChatUnreadMessage = try context.insertNew(CDChatUnreadMessage.self)
                    unread.messageId = message.id
                    unread.chat = chat
                }

            }
        }
    }
}


/// Fails selected `performRead` calls before they reach the store, leaving
/// every other operation untouched.
private final class FailingReadsService: CoreDataServiceProtocol {
    private let base: CoreDataServiceProtocol
    private let failingCalls: Set<Int>
    private let calls = OSAllocatedUnfairLock(initialState: 0)

    init(base: CoreDataServiceProtocol, failingCalls: Set<Int>) {
        self.base = base
        self.failingCalls = failingCalls
    }

    var configuration: CoreDataServiceConfigurationProtocol { base.configuration }

    func performAsync(block: @escaping CoreDataContextInvocationBlock) {
        base.performAsync(block: block)
    }

    func performWrite<T>(
        _ block: @escaping CoreDataContextBlock<T>,
        completion: @escaping CoreDataResultBlock<T>
    ) {
        base.performWrite(block, completion: completion)
    }

    func performRead<T>(
        _ block: @escaping CoreDataContextBlock<T>,
        completion: @escaping CoreDataResultBlock<T>
    ) {
        let call = calls.withLock { count in
            count += 1
            return count
        }
        if failingCalls.contains(call) {
            completion(.failure(CoreDataServiceError.contextUnavailable))
            return
        }
        base.performRead(block, completion: completion)
    }

    func performObserve(block: @escaping CoreDataContextInvocationBlock) {
        base.performObserve(block: block)
    }

    func performWithObserver(block: @escaping CoreDataWriterObserverBlock) {
        base.performWithObserver(block: block)
    }

    func close() throws { try base.close() }
    func drop() throws { try base.drop() }
}
