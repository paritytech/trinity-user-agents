import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import Testing
import TrUAPIHost
@testable import polkadot_app

/// `update_feed` into a room that the host stores, through the rust chat bridge and the chat store. The core decides
/// each update from the snapshot the store reads, and asks for the write; its rules are tested in Rust
/// (`host_logic::chat_rooms` and `runtime::chat_feed_storage`). These tests check what the store reads for the core,
/// and what it makes of a write, with the write each test names. The ids in the names of the tests are the cases of
/// the shared acceptance list.
struct ChatProductFeedTests {
    private let fixture = ProductRoomFixture()

    // MARK: - Reads

    /// The core gets the pushed and the bare message of each id apart, with their authors, and the reply the same
    /// way. FEED-NEW-002 and FEED-OWN: the core refuses a duplicate or a change to a message of the user from this.
    @Test func theSnapshotHoldsThePushedAndTheBareMessageOfEachId() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("hi"), roomId: "lobby")
        try await fixture.save(user)
        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "a"))))

        let snapshot = try await bridge.readFeed(
            roomId: "lobby",
            read: ChatFeedRead(messageId: "m1", replyTo: user.messageId)
        )

        #expect(snapshot == ChatFeedSnapshot(room: ChatFeedRoomSnapshot(
            chatKey: Chat.ProductMessageId.chatKey(of: fixture.chatId("lobby")),
            persist: true,
            target: ChatFeedMatches(pushed: ChatStoredMessage(storedId: stored("m1"), author: .product), bare: nil),
            replyTo: ChatFeedMatches(pushed: nil, bare: ChatStoredMessage(storedId: user.messageId, author: .user))
        )))
    }

    /// FEED-EDIT-003, FEED-DEL-003, FEED-REACT-001: a message the room does not hold reads as no message.
    @Test func aMessageTheRoomDoesNotHoldReadsAsNone() async throws {
        let bridge = try await openRoom()

        let target = try await bridge.readFeed(roomId: "lobby", read: ChatFeedRead(messageId: "m9", replyTo: nil))
            .room?.target

        #expect(target == ChatFeedMatches(pushed: nil, bare: nil))
    }

    /// FEED-NEW-003: a message of another room with the same id is not in this room's snapshot.
    @Test func twoRoomsCanHoldTheSameId() async throws {
        let bridge = try await openRoom()
        _ = try await fixture.context.createRoom(for: fixture.bot, roomId: "other", name: "Other", icon: nil)

        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "a"))))
        let other = try await bridge.readFeed(roomId: "other", read: ChatFeedRead(messageId: "m1", replyTo: nil))
        _ = try await bridge.write(
            .insert(storedId: stored("m1", room: "other"), replyTo: nil),
            of: .new(message("m1", body: .text(text: "b"))),
            roomId: "other"
        )

        #expect(other.room?.target == ChatFeedMatches(pushed: nil, bare: nil))
        #expect(try await fixture.messages("lobby").map(\.content) == [.text("a")])
        #expect(try await fixture.messages("other").map(\.content) == [.text("b")])
    }

    /// An edit row is how the host marks a message edited. It is not a message of the room, so no id reads it.
    @Test func anEditRowReadsAsNoMessage() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "draft"))))
        _ = try await bridge.write(
            .edit(storedId: stored("m1"), editedAt: 1_700_000_000_500),
            of: .edited(messageId: "m1", body: .text(text: "final"), editedAt: 1_700_000_000_500)
        )
        let editId = Chat.ProductMessageId.editRecord(of: stored("m1"))

        let target = try await bridge.readFeed(roomId: "lobby", read: ChatFeedRead(messageId: editId, replyTo: nil))
            .room?.target

        #expect(target == ChatFeedMatches(pushed: nil, bare: nil))
    }

    /// FEED-ROOM-003: a room the product does not host reads as no room.
    @Test func aRoomThatDoesNotExistReadsAsNoRoom() async throws {
        let bridge = await fixture.bridge()

        #expect(try await bridge.readFeed(roomId: "gone", read: ChatFeedRead(messageId: "m1", replyTo: nil))
            == ChatFeedSnapshot(room: nil))
    }

    // MARK: - Writes the core asks for only while the room reads as it did

    /// Two `New` updates with one id read the same empty room. The first write commits; the second finds the room
    /// changed, writes nothing and answers what it reads now, from which the core answers `DuplicateMessage`.
    @Test func twoConcurrentNewUpdatesWithOneIdStoreOneMessage() async throws {
        let bridge = try await openRoom()
        let read = ChatFeedRead(messageId: "m1", replyTo: nil)
        let expected = try await bridge.readFeed(roomId: "lobby", read: read)
        let apply = { (text: String) in
            ChatFeedApply(
                read: read,
                expected: expected,
                write: .insert(storedId: stored("m1"), replyTo: nil),
                update: .new(message("m1", body: .text(text: text)))
            )
        }

        async let first = bridge.applyFeed(roomId: "lobby", apply: apply("a"))
        async let second = bridge.applyFeed(roomId: "lobby", apply: apply("b"))
        let outcomes = try await [first, second]

        let held = ChatFeedMatches(pushed: ChatStoredMessage(storedId: stored("m1"), author: .product), bare: nil)
        #expect(outcomes.filter { $0 == .committed }.count == 1)
        #expect(outcomes.contains { outcome in
            guard case let .changed(current) = outcome else { return false }
            return current.room?.target == held
        })
        #expect(try await fixture.messages("lobby").count == 1)
    }

    /// A message deleted after the core read it: the delete it decided finds the room changed and writes nothing.
    @Test func aWriteAfterALateDeleteWritesNothing() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "a"))))
        let read = ChatFeedRead(messageId: "m1", replyTo: nil)
        let expected = try await bridge.readFeed(roomId: "lobby", read: read)
        _ = try await bridge.write(.delete(storedId: stored("m1")), of: .deleted(messageId: "m1"))

        let outcome = try await bridge.applyFeed(roomId: "lobby", apply: ChatFeedApply(
            read: read,
            expected: expected,
            write: .edit(storedId: stored("m1"), editedAt: 2),
            update: .edited(messageId: "m1", body: .text(text: "late"), editedAt: 2)
        ))

        #expect(outcome == .changed(current: try await bridge.readFeed(roomId: "lobby", read: read)))
        #expect(try await fixture.messages("lobby").isEmpty)
    }

    /// A room deleted after the core read it: the write finds no room and writes nothing.
    @Test func aWriteAfterTheRoomIsGoneWritesNothing() async throws {
        let bridge = try await openRoom()
        let read = ChatFeedRead(messageId: "m1", replyTo: nil)
        let expected = try await bridge.readFeed(roomId: "lobby", read: read)
        _ = try await bridge.deleteRoom(roomId: "lobby")

        let outcome = try await bridge.applyFeed(roomId: "lobby", apply: ChatFeedApply(
            read: read,
            expected: expected,
            write: .insert(storedId: stored("m1"), replyTo: nil),
            update: .new(message("m1", body: .text(text: "late")))
        ))

        #expect(outcome == .changed(current: ChatFeedSnapshot(room: nil)))
        #expect(try await fixture.messages("lobby").isEmpty)
    }

    /// The app reads beside its writer, and a read fetches the room and each message apart. A delete that commits
    /// between those fetches would give the core a room without a message it holds, and the core would refuse the
    /// update with no write to check it. The read of the core waits for a write under way and reads what it left.
    @Test(.timeLimit(.minutes(1)))
    func aReadWaitsForAWriteUnderWayInTheAppStore() async throws {
        let fixture = ProductRoomFixture(concurrencyMode: CoreDataConcurrencyPolicy.app)
        _ = try await fixture.context.createRoom(for: fixture.bot, roomId: "lobby", name: "Lobby", icon: nil)
        let bridge = await fixture.bridge()
        let storedId = Chat.ProductMessageId.stored("m1", in: fixture.chatId("lobby"))
        _ = try await bridge.write(
            .insert(storedId: storedId, replyTo: nil),
            of: .new(message("m1", body: .text(text: "a")))
        )
        let deleteStarted = DispatchSemaphore(value: 0)
        let finishDelete = DispatchSemaphore(value: 0)

        let delete = Task {
            try await fixture.storageFacade.databaseService.performWrite { context in
                let entity: CDChatMessage? = try context.first(for: .chatMessage(with: storedId))
                try context.delete(#require(entity))
                deleteStarted.signal()
                finishDelete.wait()
            }
        }
        await Task.detached { deleteStarted.wait() }.value
        let read = Task {
            try await bridge.readFeed(roomId: "lobby", read: ChatFeedRead(messageId: "m1", replyTo: nil))
        }
        // A read beside the writer has answered well within this time, with the message the delete has not
        // committed yet.
        try await Task.sleep(for: .milliseconds(300))
        finishDelete.signal()
        try await delete.value

        #expect(try await read.value.room?.target == ChatFeedMatches(pushed: nil, bare: nil))
    }

    // MARK: - New

    @Test func aNewTextIsAProductMessageUnderARoomScopedId() async throws {
        let bridge = try await openRoom()

        #expect(try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "hi")))) == .committed)

        let held = try #require(try await fixture.messages("lobby").last)
        #expect(held.messageId == Chat.ProductMessageId.stored("m1", in: fixture.chatId("lobby")))
        #expect(held.origin == .chatExtension(fixture.productId))
        #expect(held.content == .text("hi"))
        #expect(held.status == .incoming(.new))
        #expect(held.timestamp == 1_700_000_000_000)
        #expect(try await fixture.storedChat("lobby")?.message?.messageId == held.messageId)
    }

    @Test(arguments: BodyCase.all)
    func eachBodyKindIsStoredAsAContentTheRoomDraws(_ bodyCase: BodyCase) async throws {
        let bridge = try await openRoom()

        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: bodyCase.body)))

        #expect(try await fixture.messages("lobby").last?.content == bodyCase.content)
    }

    @Test func aTextThatRepliesQuotesTheMessageOfTheRoom() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("question"), roomId: "lobby")
        try await fixture.save(user)

        _ = try await bridge.write(
            .insert(storedId: stored("m1"), replyTo: user.messageId),
            of: .new(message("m1", body: .text(text: "answer"), replyTo: user.messageId))
        )
        _ = try await bridge.write(
            .insert(storedId: stored("m2"), replyTo: stored("m1")),
            of: .new(message("m2", body: .text(text: "again"), replyTo: "m1"))
        )
        _ = try await bridge.write(
            .insert(storedId: stored("m3"), replyTo: nil),
            of: .new(message("m3", body: .text(text: "lost"), replyTo: "nowhere"))
        )

        let contents = try await fixture.messages("lobby").map(\.content)
        #expect(contents == [
            .text("question"),
            .reply(.init(messageId: user.messageId, ownContent: .init(text: "answer", attachments: nil))),
            .reply(.init(messageId: stored("m1"), ownContent: .init(text: "again", attachments: nil))),
            .text("lost")
        ])
    }

    /// FEED-NEW-004: a participant of the product other than the product itself writes a product message.
    @Test func aContactOfTheProductCanPost() async throws {
        let bridge = try await openRoom()

        _ = try await bridge.write(
            .insert(storedId: stored("m2"), replyTo: nil),
            of: .new(message("m2", body: .text(text: "hey"), participant: "contact"))
        )

        let held = try #require(try await fixture.messages("lobby").last)
        #expect(held.origin == .chatExtension(fixture.productId))
        #expect(held.messageId == stored("m2"))
    }

    /// OPEN-REPLY-MISSING: the native chat quotes only a text, so a custom body that replies keeps no quote.
    @Test func aCustomBodyThatRepliesIsStoredWithoutAQuote() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "question"))))
        let custom = ChatMessageBody.custom(message: ChatCustomBody(messageType: "poll", payload: Data([1])), alt: nil)

        _ = try await bridge.write(
            .insert(storedId: stored("m2"), replyTo: stored("m1")),
            of: .new(message("m2", body: custom, replyTo: "m1"))
        )

        guard case .customRendered = try await fixture.messages("lobby").last?.content else {
            Issue.record("a custom body is stored as a custom message")
            return
        }
    }

    // MARK: - Edited and replaced

    @Test func anEditReplacesTheContentAndMarksTheMessageEdited() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "draft"))))

        for text in ["draft 2", "final"] {
            _ = try await bridge.write(
                .edit(storedId: stored("m1"), editedAt: 1_700_000_000_500),
                of: .edited(messageId: "m1", body: .text(text: text), editedAt: 1_700_000_000_500)
            )
        }

        let original = stored("m1")
        let messages = try await fixture.messages("lobby")
        let byId = Dictionary(uniqueKeysWithValues: messages.map { ($0.messageId, $0.content) })
        #expect(byId == [
            original: .text("final"),
            Chat.ProductMessageId.editRecord(of: original): .edited(
                .init(messageId: original, newContent: .init(text: "final", attachments: nil))
            )
        ])
        #expect(try await fixture.storedChat("lobby")?.message?.content == .text("final"))
    }

    /// A message that the product draws again in place shows no "edited" (`Replaced`).
    @Test func aReplacedMessageDrawsAgainWithoutAnEdit() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.write(
            .insert(storedId: stored("m1"), replyTo: nil),
            of: .new(message("m1", body: .text(text: "Waiting for the other player")))
        )

        _ = try await bridge.write(
            .replace(storedId: stored("m1"), replyTo: nil),
            of: .replaced(message("m1", body: .text(text: "The game started")))
        )

        #expect(try await fixture.messages("lobby").map(\.content) == [.text("The game started")])
    }

    /// Two edits of one message keep one edit row, which links to that message, and leave the other messages
    /// of the room alone.
    @Test func twoEditsOfAMessageKeepOneEditRowAndLeaveTheOtherMessagesAlone() async throws {
        let bridge = try await openRoom()
        for (id, text) in [("m1", "first"), ("m2", "second")] {
            _ = try await bridge.write(.insert(storedId: stored(id), replyTo: nil), of: .new(message(id, body: .text(text: text))))
        }

        for (text, editedAt) in [("first 2", UInt64(1_700_000_000_500)), ("first 3", 1_700_000_000_900)] {
            _ = try await bridge.write(
                .edit(storedId: stored("m1"), editedAt: editedAt),
                of: .edited(messageId: "m1", body: .text(text: text), editedAt: editedAt)
            )
        }

        let first = stored("m1")
        let second = stored("m2")
        let messages = try await fixture.messages("lobby")
        #expect(messages.map(\.messageId) == [first, second, Chat.ProductMessageId.editRecord(of: first)])
        #expect(messages.map(\.content) == [
            .text("first 3"),
            .text("second"),
            .edited(.init(messageId: first, newContent: .init(text: "first 3", attachments: nil)))
        ])
        #expect(messages.last?.timestamp == 1_700_000_000_900)
    }

    /// A pushed message is stored under the raw chat id, which starts with the number of the chat type, whatever
    /// the product and the room are called. An edit row id starts with `edit/`. So for every product room the
    /// two kinds of id cannot meet, and an edit row id is not the id of a pushed message in any room.
    @Test func pushedMessageIdsAndEditRowIdsAreDisjoint() {
        let chatIds: [Chat.Id] = [
            .chatExtension("game.dot", roomId: "lobby"),
            .chatExtension("game.dot", roomId: nil),
            .chatExtension("game.dot", roomId: ""),
            .chatExtension("edit", roomId: "edit"),
            .chatExtension("a/b:c", roomId: "d/e:f")
        ]
        let editPrefix = Chat.ProductMessageId.editRecord(of: "")

        for chatId in chatIds {
            let pushedPrefix = Chat.ProductMessageId.stored("", in: chatId)
            #expect(pushedPrefix.hasPrefix("\(Chat.Id.ChatType.chatExtension.rawValue):"))
            #expect(!pushedPrefix.hasPrefix(editPrefix))
            #expect(!editPrefix.hasPrefix(pushedPrefix))

            let editId = Chat.ProductMessageId.editRecord(of: Chat.ProductMessageId.stored("m1", in: chatId))
            #expect(!editId.hasPrefix(pushedPrefix))
            #expect(Chat.ProductMessageId.product(editId, in: chatId) == editId)
        }
    }

    // MARK: - Deleted

    /// A delete takes the message out of the room with its edit and its unread mark, and the chat list shows the
    /// message before it.
    @Test func aDeleteRemovesTheMessageAndTheChatListShowsTheMessageBefore() async throws {
        let bridge = try await openRoom()
        for (id, text) in [("m1", "a"), ("m2", "b")] {
            _ = try await bridge.write(.insert(storedId: stored(id), replyTo: nil), of: .new(message(id, body: .text(text: text))))
        }
        _ = try await bridge.write(
            .edit(storedId: stored("m2"), editedAt: 1_700_000_000_500),
            of: .edited(messageId: "m2", body: .text(text: "b2"), editedAt: 1_700_000_000_500)
        )

        _ = try await bridge.write(.delete(storedId: stored("m2")), of: .deleted(messageId: "m2"))

        #expect(try await fixture.messages("lobby").map(\.content) == [.text("a")])
        let chat = try #require(try await fixture.storedChat("lobby"))
        #expect(chat.message?.content == .text("a"))
        #expect(chat.unreadDisplayMessageCount == 1)
    }

    /// FEED-DEL-001: a delete also removes the reactions of the message.
    @Test func aDeleteRemovesTheReactionsOfTheMessage() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "a"))))
        _ = try await bridge.write(
            .placeReaction(storedId: stored("m1"), participantId: "contact", emoji: "👍"),
            of: .reactionPlaced(messageId: "m1", participantId: "contact", emoji: "👍")
        )

        #expect(try await bridge.write(.delete(storedId: stored("m1")), of: .deleted(messageId: "m1")) == .committed)

        let reactionCount = try await fixture.storageFacade.databaseService.performRead { context in
            try context.count(for: CDChatMessageReaction.fetchRequest())
        }
        #expect(reactionCount == 0)
    }

    // MARK: - Reactions

    /// FEED-REACT-002, FEED-REACT-003 and FEED-REACT-005: participants react to a message of the user, one row
    /// for each participant and emoji, and the same reaction twice keeps one row.
    @Test func reactionsOfProductParticipantsAddUpWithTheUser() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("hi"), roomId: "lobby")
        try await fixture.save(user)
        let react = { (participant: String) in
            try await bridge.write(
                .placeReaction(storedId: user.messageId, participantId: participant, emoji: "👍"),
                of: .reactionPlaced(messageId: user.messageId, participantId: participant, emoji: "👍")
            )
        }

        for participant in ["product", "alice", "bob", "alice"] {
            _ = try await react(participant)
        }
        #expect(try await reactions(of: user.messageId) == ["👍", "👍", "👍"])

        _ = try await bridge.write(
            .removeReaction(storedId: user.messageId, participantId: "bob", emoji: "👍"),
            of: .reactionRemoved(messageId: user.messageId, participantId: "bob", emoji: "👍")
        )
        #expect(try await reactions(of: user.messageId) == ["👍", "👍"])
        #expect(try await fixture.messages("lobby").first?.reactions.allSatisfy {
            $0.origin == .chatExtension(fixture.productId)
        } == true)
    }

    /// FEED-REACT-004: removing a reaction that is not there commits and changes nothing.
    @Test func removingAReactionThatIsNotThereChangesNothing() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "hi"))))

        #expect(try await bridge.write(
            .removeReaction(storedId: stored("m1"), participantId: "contact", emoji: "👍"),
            of: .reactionRemoved(messageId: "m1", participantId: "contact", emoji: "👍")
        ) == .committed)
        #expect(try await reactions(of: stored("m1")).isEmpty)
    }

    // MARK: - Status

    @Test(arguments: [
        (ChatMessageStatus.sent, Chat.LocalMessage.Status.outgoing(.sent)),
        (.delivered, .outgoing(.delivered)),
        (.read, .outgoing(.delivered)),
        (.failed, .outgoing(.failed)),
        (.preparing, .outgoing(.new))
    ])
    func aStatusChangesAMessageOfTheUser(status: ChatMessageStatus, stored: Chat.LocalMessage.Status) async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("hi"), roomId: "lobby")
        try await fixture.save(user)

        _ = try await bridge.write(
            .setStatus(storedId: user.messageId, status: status),
            of: .statusChanged(messageId: user.messageId, status: status)
        )

        #expect(try await fixture.messages("lobby").first?.status == stored)
    }

    // MARK: - Transactions

    /// ADAPT-TXN-001: the comparison and the writes share one Core Data transaction. An edit that fails after it
    /// replaced the body leaves no partial state: the write throws, the message keeps its body, and a later write
    /// does not save the half-written edit.
    @Test func aFailedWriteRollsBackEveryWriteOfItsTransaction() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.write(.insert(storedId: stored("m1"), replyTo: nil), of: .new(message("m1", body: .text(text: "draft"))))
        // A row of another room holds the id of the edit row of m1, so the edit fails at its last write.
        _ = try await fixture.context.createRoom(for: fixture.bot, roomId: "other", name: "Other", icon: nil)
        try await fixture.save(fixture.userMessage(
            .text("elsewhere"),
            roomId: "other",
            id: Chat.ProductMessageId.editRecord(of: stored("m1"))
        ))

        await #expect(throws: (any Error).self) {
            _ = try await bridge.write(
                .edit(storedId: stored("m1"), editedAt: 1_700_000_000_500),
                of: .edited(messageId: "m1", body: .text(text: "final"), editedAt: 1_700_000_000_500)
            )
        }
        _ = try await bridge.write(.insert(storedId: stored("m2"), replyTo: nil), of: .new(message("m2", body: .text(text: "next"))))

        #expect(try await fixture.messages("lobby").map(\.content) == [.text("draft"), .text("next")])
        #expect(try await fixture.messages("other").map(\.content) == [.text("elsewhere")])
    }

    // MARK: - Rooms

    /// FEED-PERSIST-001: this host keeps no room whose product keeps the messages, so every room it holds reads
    /// `persist`, and a write the core only shows stores nothing.
    @Test func aWriteThatIsOnlyShownStoresNothing() async throws {
        let bridge = try await openRoom()

        #expect(try await bridge.write(.showOnly, of: .new(message("m1", body: .text(text: "hi")))) == .committed)

        #expect(try await fixture.messages("lobby").isEmpty)
    }
}

/// One body of a `New` update and the content that the store keeps for it.
struct BodyCase: CustomTestStringConvertible, Sendable {
    let testDescription: String
    let body: ChatMessageBody
    let content: Chat.LocalMessage.Content

    private static let hop = ChatResource.hop(
        identifier: Data(repeating: 1, count: 32),
        ticket: Data(repeating: 2, count: 32),
        node: "wss://hop",
        size: 3
    )

    private static let meta = ChatMediaMeta(
        mimeType: "image/png",
        sizeBytes: 3,
        width: 4,
        height: 5,
        placeholder: "L",
        alt: nil,
        durationMs: nil
    )

    static let all: [BodyCase] = [
        BodyCase(testDescription: "text", body: .text(text: "plain"), content: .text("plain")),
        BodyCase(
            testDescription: "caption without media",
            body: .richText(text: "**bold**", media: []),
            content: .text("**bold**")
        ),
        // This host draws the caption of a media body, and no photo or video.
        BodyCase(
            testDescription: "photo with a caption",
            body: .richText(text: "look", media: [.image(resource: hop, meta: meta)]),
            content: .text("look")
        ),
        BodyCase(
            testDescription: "photo without a caption",
            body: .richText(text: nil, media: [.image(resource: hop, meta: meta)]),
            content: .unsupported(nil)
        ),
        BodyCase(
            testDescription: "accepted",
            body: .event(.requestAccepted),
            content: .chatAccepted(.init(messageId: ""))
        ),
        BodyCase(testDescription: "contact added", body: .event(.contactAdded), content: .contactAdded),
        BodyCase(testDescription: "left", body: .event(.leftChat), content: .leftChat),
        BodyCase(testDescription: "unsupported", body: .event(.unsupported), content: .unsupported(nil)),
        BodyCase(
            testDescription: "call",
            body: .call(ChatCallRecord(video: false, answeredAt: nil, closed: nil)),
            content: .unsupported(nil)
        ),
        BodyCase(
            testDescription: "payment",
            body: .payment(ChatPaymentRecord(amount: "42", legacy: false)),
            content: .unsupported(nil)
        ),
        // The product draws a custom body, as it draws a custom message that it posts.
        BodyCase(
            testDescription: "custom",
            body: .custom(message: ChatCustomBody(messageType: "poll", payload: Data([1, 2])), alt: "A poll"),
            content: .customRendered(
                .init(
                    decoderId: MessageDecoderIdentifier.product.rawValue,
                    data: Data([1, 2]),
                    identifier: "poll",
                    alt: "A poll"
                )
            )
        )
    ]
}

private extension ChatProductFeedTests {
    func openRoom() async throws -> RustChatExecutionBridge {
        _ = try await fixture.context.createRoom(for: fixture.bot, roomId: "lobby", name: "Lobby", icon: nil)
        return await fixture.bridge()
    }

    func message(
        _ id: String,
        body: ChatMessageBody,
        participant: String = "product",
        replyTo: String? = nil
    ) -> ChatMessage {
        ChatMessage(
            messageId: id,
            origin: ChatMessageOrigin(participantId: participant),
            timestamp: 1_700_000_000_000,
            body: body,
            status: .sent,
            reply: replyTo.map { ChatReply(messageId: $0, preview: nil) },
            editedAt: nil,
            reactions: [],
            request: false
        )
    }

    func stored(_ id: String, room: String = "lobby") -> String {
        Chat.ProductMessageId.stored(id, in: fixture.chatId(room))
    }

    func reactions(of storedId: String) async throws -> [String] {
        try await fixture.messages("lobby").first { $0.messageId == storedId }?.reactions.map(\.emoji) ?? []
    }
}
