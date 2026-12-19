import Foundation
import PolkadotUI
import Testing
import TrUAPIHost
import UIKit
@testable import polkadot_app

@Suite("Rust product room store adapter")
struct RustNativeProductRoomStoreTests {
    @MainActor
    @Test func hiddenScreensDoNotRestartWhenTheAppReturns() {
        let center = NotificationCenter()
        let observation = ChatScreenObservation()
        var changes: [Bool] = []
        observation.bind(center: center, foreground: true) { changes.append($0) }
        observation.setVisible(true)
        observation.setVisible(true)
        center.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.post(name: UIApplication.willEnterForegroundNotification, object: nil)
        observation.setVisible(false)
        center.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.post(name: UIApplication.willEnterForegroundNotification, object: nil)
        #expect(changes == [false, true, false, true, false])
    }

    @Test func aRefusalShowsTheReasonOfTheProductOrWhatItRefused() {
        let explained = NativeChatRefusal(messageId: "m1", action: .message, reason: "No links, please.")
        let unexplained = NativeChatRefusal(messageId: "m2", action: .edit, reason: nil)
        #expect(explained.notice == "No links, please.")
        #expect(unexplained.notice == String(localized: .ChatExtension.refusedEdit))
    }

    @Test("each sent message draws its own read tick: a later read message leaves an earlier one delivered")
    func readIsDrawnPerMessage() async throws {
        let (store, handle, _, directory) = try await makeStore()
        defer { try? FileManager.default.removeItem(atPath: directory) }
        func sent(_ id: String, status: ChatMessageStatus, order: Int64) -> ImportedChatMessage {
            ImportedChatMessage(
                messageId: id,
                author: .user,
                originParticipantId: "user",
                timestamp: UInt64(order) * 1_000,
                body: .text(text: id),
                status: status,
                replyTo: nil,
                editedAt: nil,
                revision: nil,
                order: order,
                unread: false,
                reactions: []
            )
        }
        _ = try await handle.importProductRoom(room: ImportedProductRoom(
            productId: try ProductId("jollity.paseo"),
            roomId: "lobby",
            name: "Lobby",
            icon: nil,
            footer: .textInput,
            createdAt: 1_000,
            messages: [sent("first", status: .delivered, order: 1), sent("second", status: .read, order: 2)]
        ))

        let messages = try await store.messages(
            productId: "jollity.paseo",
            roomId: "lobby",
            afterOrder: nil,
            limit: nil
        )
        let model = try await store.roomModel(productId: "jollity.paseo", roomId: "lobby")

        // With no room-wide read order, the chat screen draws each message from its own status.
        let ticks = messages.map { message -> ChatMessageStatusViewConfiguration.OutboxStatus? in
            guard case let .outgoing(status) = message.status else { return nil }
            return status.configurationStatus(isSeenByPeer: false)
        }
        #expect(model?.peerSeenOrder == 0)
        #expect(ticks == [.delivered, .seen])
    }

    /// A product can delete the quoted message while the user writes the reply. The store must refuse the
    /// reply with an error the chat screen can tell apart, so it keeps the draft, and must not store it unquoted.
    @Test(.timeLimit(.minutes(1)))
    func aReplyToADeletedMessageIsRefusedAndStoresNothing() async throws {
        let (store, _, _, directory) = try await makeStore()
        defer { try? FileManager.default.removeItem(atPath: directory) }
        let product = "sample.testnet"
        _ = try await store.placeRoom(productId: product, roomId: "room", name: "Room")
        let reply = Chat.LocalMessage.Content.reply(.init(
            messageId: "deleted",
            ownContent: ChatRemoteMessageContent.RichText(text: "answer", attachments: nil)
        ))

        await #expect(throws: ProductRoomStoreError.unknownMessage) {
            _ = try await store.appendUserMessage(
                productId: product, roomId: "room", messageId: nil, content: reply, replyTo: nil, timestamp: nil
            )
        }
        var feed = store.roomMessagesStream(productId: product, roomId: "room").makeAsyncIterator()
        #expect(try await feed.next()?.isEmpty == true)
    }

    @Test(.timeLimit(.minutes(1)))
    func revisionStreamsRefreshTheListAndFeedAndEndOnReset() async throws {
        let (store, handle, _, directory) = try await makeStore()
        defer { try? FileManager.default.removeItem(atPath: directory) }
        let product = "sample.testnet"
        var list = store.roomListStream(productId: product).makeAsyncIterator()
        #expect(try await list.next()?.isEmpty == true)
        _ = try await store.placeRoom(productId: product, roomId: "room", name: "Room")
        #expect(try await list.next()?.count == 1)
        var feed = store.roomMessagesStream(productId: product, roomId: "room").makeAsyncIterator()
        #expect(try await feed.next()?.isEmpty == true)
        let sent = try await store.appendUserMessage(
            productId: product, roomId: "room", messageId: "one", content: .text("hello"), replyTo: nil, timestamp: nil
        )
        #expect(sent.hostPostsToProduct, "a room that did not register for user actions keeps MessagePosted")
        #expect(try await feed.next()?.map(\.messageId) == ["one"])
        #expect(try await list.next()?.first?.message?.messageId == "one")
        _ = try await store.deleteRoom(productId: product, roomId: "room")
        #expect(try await list.next()?.isEmpty == true)
        try await handle.closeDatabase()
        #expect(try await list.next() == nil)
    }

    /// Only the account signed in on the runtime that installed the store retries or drops its messages. A store
    /// no runtime installed has no such account, so nothing of the user's changes.
    @Test(.timeLimit(.minutes(1)))
    func withoutASignedInAccountNoMessageGoesAgainOrAway() async throws {
        let (store, _, _, directory) = try await makeStore()
        defer { try? FileManager.default.removeItem(atPath: directory) }
        let product = "sample.testnet"
        _ = try await store.placeRoom(productId: product, roomId: "room", name: "Room")
        _ = try await store.appendUserMessage(
            productId: product, roomId: "room", messageId: "one", content: .text("hello"), replyTo: nil, timestamp: nil
        )

        let feed = try await store.feed(productId: product, roomId: "room")
        let retried = try await store.retryOutboxMessage(productId: product, roomId: "room", messageId: "one")
        let resent = try await store.resendStaleText(productId: product, roomId: "room", messageId: "one")
        let discarded = try await store.discardOutboxMessage(productId: product, roomId: "room", messageId: "one")

        #expect(feed.messages.map(\.messageId) == ["one"])
        #expect(feed.failedSends.isEmpty)
        #expect(!retried && !resent && !discarded)
    }

    @MainActor
    @Test func editHistoryExcludesEditsOfOtherMessagesInTheSameRoom() async throws {
        let (store, handle, _, directory) = try await makeStore()
        defer { try? FileManager.default.removeItem(atPath: directory) }
        let product = "sample.testnet"
        let room = "test"
        _ = try await store.placeRoom(productId: product, roomId: room, name: "Test")
        for id in ["first", "second"] {
            _ = try await store.appendUserMessage(
                productId: product, roomId: room, messageId: id, content: .text(id), replyTo: nil, timestamp: nil
            )
            _ = try await store.editUserMessage(productId: product, roomId: room, messageId: id, newText: "edited \(id)")
        }
        let rows = try await store.messages(productId: product, roomId: room, afterOrder: nil, limit: nil)
        try await handle.closeDatabase()
        let interactor = EditHistoryInteractor(messageId: "first") { Array(rows.reversed()) }
        let output = HistoryOutput()
        interactor.presenter = output
        interactor.fetchEditHistory()
        for _ in 0 ..< 100 where output.result == nil { try await Task.sleep(for: .milliseconds(20)) }
        let result = try #require(output.result)
        #expect(result.currentMessage.text == "edited first")
        #expect(result.historyItems.count == 1)
    }

    @MainActor
    @Test("the edit history shows each kept version at the time it was saved, and the feed keeps the send time")
    func editHistoryUsesSavedRevisionTimes() async throws {
        let (store, handle, _, directory) = try await makeStore()
        defer { try? FileManager.default.removeItem(atPath: directory) }
        let product = "jollity.paseo"
        func edited(
            _ messageId: String,
            sentAt: UInt64,
            current: String,
            editedAt: UInt64,
            revision: NativeChatRevision,
            order: Int64
        ) -> ImportedChatMessage {
            ImportedChatMessage(
                messageId: messageId,
                author: .user,
                originParticipantId: "user",
                timestamp: sentAt,
                body: .text(text: current),
                status: .delivered,
                replyTo: nil,
                editedAt: editedAt,
                revision: revision,
                order: order,
                unread: false,
                reactions: []
            )
        }
        // "many" was edited A, B, C, D: the store keeps D and C, saved at 3_000. "once" was edited A to B.
        _ = try await handle.importProductRoom(room: ImportedProductRoom(
            productId: try ProductId(product),
            roomId: "lobby",
            name: "Lobby",
            icon: nil,
            footer: .textInput,
            createdAt: 1_000,
            messages: [
                edited(
                    "many",
                    sentAt: 1_000,
                    current: "D",
                    editedAt: 4_000,
                    revision: NativeChatRevision(body: .text(text: "C"), editedAt: 3_000),
                    order: 1
                ),
                edited(
                    "once",
                    sentAt: 5_000,
                    current: "B",
                    editedAt: 6_000,
                    revision: NativeChatRevision(body: .text(text: "A"), editedAt: nil),
                    order: 2
                )
            ]
        ))

        let many = try await editHistory(of: "many", in: store, productId: product)
        #expect(many.currentMessage.text == "D")
        #expect(many.currentMessage.timestamp == Date.fromChatTimestamp(4_000))
        #expect(many.historyItems.map(\.diffParts) == [TextDiffCalculator().computeDiff(from: "C", to: "D")])
        #expect(many.historyItems.map(\.timestamp) == [Date.fromChatTimestamp(4_000)])
        #expect(many.originalTimestamp == Date.fromChatTimestamp(3_000))

        let once = try await editHistory(of: "once", in: store, productId: product)
        #expect(once.currentMessage.text == "B")
        #expect(once.currentMessage.timestamp == Date.fromChatTimestamp(6_000))
        #expect(once.historyItems.map(\.diffParts) == [TextDiffCalculator().computeDiff(from: "A", to: "B")])
        #expect(once.historyItems.map(\.timestamp) == [Date.fromChatTimestamp(6_000)])
        #expect(once.originalTimestamp == Date.fromChatTimestamp(5_000))

        // The conversation keeps each message at its send time, with the edit mark at the edit time.
        let feed = try await store.messages(productId: product, roomId: "lobby", afterOrder: nil, limit: nil)
        #expect(feed.map(\.messageId) == ["many", "many/edit", "once", "once/edit"])
        #expect(feed.map(\.timestamp) == [1_000, 4_000, 5_000, 6_000])
        try await handle.closeDatabase()
    }

    @Test("an imported room keeps its reply, custom card, footer, unread state and reactions")
    func importedRoom() async throws {
        let (store, handle, path, directory) = try await makeStore()
        do {
            let productId = try ProductId("jollity.paseo")
            let room = ImportedProductRoom(
                productId: productId,
                roomId: "lobby",
                name: "Lobby",
                icon: nil,
                footer: .card(ChatCustomMessage(messageType: "footer-card", payload: Data([9]))),
                createdAt: 1_000,
                messages: [
                    ImportedChatMessage(
                        messageId: "p1",
                        author: .product,
                        originParticipantId: "product",
                        timestamp: 1_000,
                        body: .text(text: "hello"),
                        status: .sent,
                        replyTo: nil,
                        editedAt: nil,
                        revision: nil,
                        order: 1,
                        unread: true,
                        reactions: [
                            ImportedChatReaction(participantId: "user", emoji: "👍", seen: true),
                            ImportedChatReaction(participantId: "product", emoji: "❤️", seen: false)
                        ]
                    ),
                    ImportedChatMessage(
                        messageId: "p2",
                        author: .product,
                        originParticipantId: "product",
                        timestamp: 2_000,
                        body: .custom(
                            message: ChatCustomBody(messageType: "card", payload: Data([1, 2, 3])),
                            alt: "A card"
                        ),
                        status: .sent,
                        replyTo: nil,
                        editedAt: nil,
                        revision: nil,
                        order: 2,
                        unread: true,
                        reactions: []
                    ),
                    ImportedChatMessage(
                        messageId: "p3",
                        author: .product,
                        originParticipantId: "product",
                        timestamp: 3_000,
                        body: .text(text: "answer"),
                        status: .read,
                        replyTo: "p1",
                        editedAt: nil,
                        revision: nil,
                        order: 3,
                        unread: false,
                        reactions: []
                    )
                ]
            )
            let outcome = try await handle.importProductRoom(room: room)
            #expect(outcome == .imported)

            let model = try await store.roomModel(productId: "jollity.paseo", roomId: "lobby")
            #expect(model?.roomMetadata?.name == "Lobby")
            #expect(model?.unreadDisplayMessageCount == 2)
            #expect(model?.hasIncomingReaction == true)
            #expect(model?.roomFooter == .card(messageType: "footer-card", payload: Data([9])))

            let messages = try await store.messages(
                productId: "jollity.paseo",
                roomId: "lobby",
                afterOrder: nil,
                limit: nil
            )
            #expect(messages.map(\.messageId) == ["p1", "p2", "p3"])

            let first = messages[0]
            #expect(first.content == .text("hello"))
            #expect(first.status == .incoming(.new))
            #expect(first.reactions.filter { $0.origin == .user }.map(\.emoji) == ["👍"])
            #expect(first.reactions.filter { $0.origin == .chatExtension("jollity.paseo") }.map(\.emoji) == ["❤️"])

            let second = messages[1]
            guard case let .customRendered(card) = second.content else {
                Issue.record("expected a custom card")
                return
            }
            #expect(card.identifier == "card")
            #expect(card.data == Data([1, 2, 3]))
            #expect(card.alt == "A card")
            #expect(second.status == .incoming(.new))

            let third = messages[2]
            guard case let .reply(reply) = third.content else {
                Issue.record("expected a reply")
                return
            }
            #expect(reply.messageId == "p1")
            #expect(reply.ownContent.text == "answer")

            let before = ChatStoreSnapshot.load(at: path)
            #expect(before.ready)
            #expect(before.rustOwnedRoomIdentifiers == ["1:jollity.paseo:lobby"])
            #expect(before.rustBadgeContributions["1:jollity.paseo:lobby"] == 2)
            #expect(before.rustBadgeTotal == 2)

            // Marking one visible message clears only its unread flag and its reaction marks.
            let seen = try await handle.markMessagesSeen(
                productId: productId,
                roomId: "lobby",
                messageIds: ["p1"],
                reactionMessageIds: ["p1"]
            )
            #expect(seen.messages == 1)
            #expect(seen.reactions == 1)

            let after = try await store.messages(
                productId: "jollity.paseo",
                roomId: "lobby",
                afterOrder: nil,
                limit: nil
            )
            #expect(after[0].status == .incoming(.seen))
            #expect(after[1].status == .incoming(.new))
            let afterModel = try await store.roomModel(productId: "jollity.paseo", roomId: "lobby")
            #expect(afterModel?.unreadDisplayMessageCount == 1)
            #expect(afterModel?.hasIncomingReaction == false)

            let middle = ChatStoreSnapshot.load(at: path)
            #expect(middle.rustBadgeContributions["1:jollity.paseo:lobby"] == 1)

            let deleted = try await store.deleteRoom(productId: "jollity.paseo", roomId: "lobby")
            #expect(deleted)
            #expect(try await store.roomModel(productId: "jollity.paseo", roomId: "lobby") == nil)
            let tombstone = ChatStoreSnapshot.load(at: path)
            #expect(tombstone.rustOwnedRoomIdentifiers == ["1:jollity.paseo:lobby"])
            #expect(tombstone.rustBadgeContributions.isEmpty)
            #expect(tombstone.rustBadgeTotal == 0)
        } catch {
            try? await handle.closeDatabase()
            try? FileManager.default.removeItem(atPath: directory)
            throw error
        }
        try? await handle.closeDatabase()
        try? FileManager.default.removeItem(atPath: directory)
    }

    @Test("a blocked legacy room holds no Rust copy")
    func blockedRoom() async throws {
        let (store, handle, _, directory) = try await makeStore()
        do {
            let productId = try ProductId("jollity.paseo")
            try await handle.blockLegacyRoom(productId: productId, roomId: "legacy")
            let outcome = try await handle.legacyRoomOwnership(productId: productId, roomId: "legacy")
            #expect(outcome == .blocked)
            #expect(try await store.roomModel(productId: "jollity.paseo", roomId: "legacy") == nil)
        } catch {
            try? await handle.closeDatabase()
            try? FileManager.default.removeItem(atPath: directory)
            throw error
        }
        try? await handle.closeDatabase()
        try? FileManager.default.removeItem(atPath: directory)
    }
}

@MainActor
private final class HistoryOutput: EditHistoryInteractorOutputProtocol {
    var result: EditHistoryResult?

    func didReceive(result: EditHistoryResult) {
        self.result = result
    }
}

private extension RustNativeProductRoomStoreTests {
    /// The history sheet's result, read through the same store call as `EditHistoryViewFactory`.
    @MainActor
    func editHistory(of messageId: String, in store: RustNativeProductRoomStore, productId: String) async throws
        -> EditHistoryResult {
        let interactor = EditHistoryInteractor(messageId: messageId) {
            (try? await store.editHistory(productId: productId, roomId: "lobby", messageId: messageId)) ?? []
        }
        let output = HistoryOutput()
        interactor.presenter = output
        interactor.fetchEditHistory()
        for _ in 0 ..< 100 where output.result == nil { try await Task.sleep(for: .milliseconds(20)) }
        return try #require(output.result)
    }

    func makeStore() async throws -> (
        store: RustNativeProductRoomStore,
        handle: NativeChatStore,
        path: String,
        directory: String
    ) {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("chat-store-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let path = directory.appendingPathComponent("chat.sqlite3").path
        let handle = try openChatStore(path: path)
        return (RustNativeProductRoomStore(handle: handle), handle, path, directory.path)
    }
}
