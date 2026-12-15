import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import Testing
import TrUAPIHost
@testable import polkadot_app

/// `update_feed` into a room that the host stores, through the rust chat bridge and the chat store. The store
/// decides each update with the core rules (`chatFeedDecision`). The ids in the names of the tests are the
/// cases of the shared Option B acceptance list.
struct ChatProductFeedTests {
    private let fixture = ProductRoomFixture()

    // MARK: - New

    @Test func aNewTextIsAProductMessageUnderARoomScopedId() async throws {
        let bridge = try await openRoom()

        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "hi"))),
            persist: true
        )

        let stored = try #require(try await fixture.messages("lobby").last)
        #expect(stored.messageId == storedId("m1", in: fixture.chatId("lobby")))
        #expect(stored.origin == .chatExtension(fixture.productId))
        #expect(stored.content == .text("hi"))
        #expect(stored.status == .incoming(.new))
        #expect(stored.timestamp == 1_700_000_000_000)
        #expect(try await fixture.storedChat("lobby")?.message?.messageId == stored.messageId)
    }

    @Test(arguments: BodyCase.all)
    func eachBodyKindIsStoredAsAContentTheRoomDraws(_ bodyCase: BodyCase) async throws {
        let bridge = try await openRoom()

        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: bodyCase.body)),
            persist: true
        )

        #expect(try await fixture.messages("lobby").last?.content == bodyCase.content)
    }

    @Test func aTextThatRepliesQuotesTheMessageOfTheRoom() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("question"), roomId: "lobby")
        try await fixture.save(user)

        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "answer"), replyTo: user.messageId)),
            persist: true
        )
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m2", body: .text(text: "again"), replyTo: "m1")),
            persist: true
        )
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m3", body: .text(text: "lost"), replyTo: "nowhere")),
            persist: true
        )

        let contents = try await fixture.messages("lobby").map(\.content)
        let firstId = storedId("m1", in: fixture.chatId("lobby"))
        #expect(contents == [
            .text("question"),
            .reply(.init(messageId: user.messageId, ownContent: .init(text: "answer", attachments: nil))),
            .reply(.init(messageId: firstId, ownContent: .init(text: "again", attachments: nil))),
            .text("lost")
        ])
    }

    /// FEED-NEW-004: a participant of the product other than the product itself writes a product message.
    @Test func aContactOfTheProductCanPost() async throws {
        let bridge = try await openRoom()

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m2", body: .text(text: "hey"), participant: "contact")),
            persist: true
        ) == .applied)

        let stored = try #require(try await fixture.messages("lobby").last)
        #expect(stored.origin == .chatExtension(fixture.productId))
        #expect(stored.messageId == storedId("m2", in: fixture.chatId("lobby")))
    }

    /// OPEN-REPLY-MISSING: the native chat quotes only a text, so a custom body that replies keeps no quote.
    @Test func aCustomBodyThatRepliesIsStoredWithoutAQuote() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "question"))),
            persist: true
        )
        let custom = ChatMessageBody.custom(message: ChatCustomBody(messageType: "poll", payload: Data([1])), alt: nil)

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m2", body: custom, replyTo: "m1")),
            persist: true
        ) == .applied)

        guard case .customRendered = try await fixture.messages("lobby").last?.content else {
            Issue.record("a custom body is stored as a custom message")
            return
        }
    }

    /// A product cannot put words in the mouth of the user.
    @Test func aProductCannotPostAsTheUser() async throws {
        let bridge = try await openRoom()

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "hi"), participant: "user")),
            persist: true
        ) == .refused(error: .notOwner))
        #expect(try await fixture.messages("lobby").isEmpty)
    }

    @Test func anIdThatTheRoomHoldsIsADuplicate() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("hi"), roomId: "lobby")
        try await fixture.save(user)
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "a"))),
            persist: true
        )

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "b"))),
            persist: true
        ) == .refused(error: .duplicateMessage))
        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message(user.messageId, body: .text(text: "c"))),
            persist: true
        ) == .refused(error: .duplicateMessage))
    }

    /// Two `New` updates with one id that arrive together are decided one after the other in the store's write
    /// transaction, so one is applied, the other is a duplicate, and the room keeps one message.
    @Test func twoConcurrentNewUpdatesWithOneIdStoreOneMessage() async throws {
        let bridge = try await openRoom()

        async let first = bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "a"))),
            persist: true
        )
        async let second = bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "b"))),
            persist: true
        )
        let outcomes = try await [first, second]

        #expect(outcomes.filter { $0 == .applied }.count == 1)
        #expect(outcomes.filter { $0 == .refused(error: .duplicateMessage) }.count == 1)
        #expect(try await fixture.messages("lobby").count == 1)
    }

    /// A product picks the id of a message in one room only, so two rooms can use the same id.
    @Test func twoRoomsCanHoldTheSameId() async throws {
        let bridge = try await openRoom()
        _ = try await fixture.context.createRoom(for: fixture.bot, roomId: "other", name: "Other", icon: nil)

        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "a"))),
            persist: true
        )
        _ = try await bridge.updateFeed(
            roomId: "other",
            update: .new(message("m1", body: .text(text: "b"))),
            persist: true
        )

        #expect(try await fixture.messages("lobby").map(\.content) == [.text("a")])
        #expect(try await fixture.messages("other").map(\.content) == [.text("b")])
    }

    // MARK: - Edited

    @Test func anEditReplacesTheContentAndMarksTheMessageEdited() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "draft"))),
            persist: true
        )

        for text in ["draft 2", "final"] {
            _ = try await bridge.updateFeed(
                roomId: "lobby",
                update: .edited(messageId: "m1", body: .text(text: text), editedAt: 1_700_000_000_500),
                persist: true
            )
        }

        let original = storedId("m1", in: fixture.chatId("lobby"))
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
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "Waiting for the other player"))),
            persist: true
        )

        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .replaced(message("m1", body: .text(text: "The game started"))),
            persist: true
        )

        #expect(try await fixture.messages("lobby").map(\.content) == [.text("The game started")])
    }

    /// FEED-REPL-002 and FEED-ORDER-001: a product cannot redraw a message of the user, and an unknown message
    /// is reported before ownership.
    @Test func aProductCannotReplaceAMessageOfTheUserOrOneThatIsNotThere() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("mine"), roomId: "lobby")
        try await fixture.save(user)

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .replaced(message(user.messageId, body: .text(text: "yours"))),
            persist: true
        ) == .refused(error: .notOwner))
        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .replaced(message("gone", body: .text(text: "x"))),
            persist: true
        ) == .refused(error: .unknownMessage))
        #expect(try await fixture.messages("lobby").map(\.content) == [.text("mine")])
    }

    @Test func aProductCannotEditAMessageOfTheUser() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("mine"), roomId: "lobby")
        try await fixture.save(user)

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .edited(messageId: user.messageId, body: .text(text: "yours"), editedAt: 1),
            persist: true
        ) == .refused(error: .notOwner))
        #expect(try await fixture.messages("lobby").map(\.content) == [.text("mine")])
    }

    @Test func anEditOfAMessageThatIsNotThereIsUnknown() async throws {
        let bridge = try await openRoom()

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .edited(messageId: "m9", body: .text(text: "x"), editedAt: 1),
            persist: true
        ) == .refused(error: .unknownMessage))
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
            let pushedPrefix = storedId("", in: chatId)
            #expect(pushedPrefix.hasPrefix("\(Chat.Id.ChatType.chatExtension.rawValue):"))
            #expect(!pushedPrefix.hasPrefix(editPrefix))
            #expect(!editPrefix.hasPrefix(pushedPrefix))

            let editId = Chat.ProductMessageId.editRecord(of: storedId("m1", in: chatId))
            #expect(!editId.hasPrefix(pushedPrefix))
            #expect(Chat.ProductMessageId.product(editId, in: chatId) == editId)
        }
    }

    /// Two edits of one message keep one edit row, which links to that message, and leave the other messages
    /// of the room alone. Each read goes to the store again.
    @Test func twoEditsOfAMessageKeepOneEditRowAndLeaveTheOtherMessagesAlone() async throws {
        let bridge = try await openRoom()
        for (id, text) in [("m1", "first"), ("m2", "second")] {
            _ = try await bridge.updateFeed(
                roomId: "lobby",
                update: .new(message(id, body: .text(text: text))),
                persist: true
            )
        }

        for (text, editedAt) in [("first 2", UInt64(1_700_000_000_500)), ("first 3", 1_700_000_000_900)] {
            _ = try await bridge.updateFeed(
                roomId: "lobby",
                update: .edited(messageId: "m1", body: .text(text: text), editedAt: editedAt),
                persist: true
            )
        }

        let chatId = fixture.chatId("lobby")
        let first = storedId("m1", in: chatId)
        let second = storedId("m2", in: chatId)
        let messages = try await fixture.messages("lobby")
        #expect(messages.map(\.messageId) == [first, second, Chat.ProductMessageId.editRecord(of: first)])
        #expect(messages.map(\.content) == [
            .text("first 3"),
            .text("second"),
            .edited(.init(messageId: first, newContent: .init(text: "first 3", attachments: nil)))
        ])
        #expect(messages.last?.timestamp == 1_700_000_000_900)
    }

    /// An edit row is how the host marks a message edited. It is not a message of the room, so a feed update
    /// cannot name it.
    @Test func aFeedUpdateCannotNameAnEditRow() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "draft"))),
            persist: true
        )
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .edited(messageId: "m1", body: .text(text: "final"), editedAt: 1_700_000_000_500),
            persist: true
        )
        let original = storedId("m1", in: fixture.chatId("lobby"))
        let editId = Chat.ProductMessageId.editRecord(of: original)
        let stored = try await fixture.messages("lobby").map(\.content)

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .reactionPlaced(messageId: editId, participantId: "alice", emoji: "👍"),
            persist: true
        ) == .refused(error: .unknownMessage))
        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .deleted(messageId: editId),
            persist: true
        ) == .refused(error: .unknownMessage))
        #expect(try await fixture.messages("lobby").map(\.content) == stored)
    }

    // MARK: - Deleted

    /// A delete takes the message out of the room with its edit and its unread mark, and the chat list shows the
    /// message before it.
    @Test func aDeleteRemovesTheMessageAndTheChatListShowsTheMessageBefore() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "a"))),
            persist: true
        )
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m2", body: .text(text: "b"))),
            persist: true
        )
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .edited(messageId: "m2", body: .text(text: "b2"), editedAt: 1_700_000_000_500),
            persist: true
        )

        _ = try await bridge.updateFeed(roomId: "lobby", update: .deleted(messageId: "m2"), persist: true)

        #expect(try await fixture.messages("lobby").map(\.content) == [.text("a")])
        let chat = try #require(try await fixture.storedChat("lobby"))
        #expect(chat.message?.content == .text("a"))
        #expect(chat.unreadDisplayMessageCount == 1)
    }

    /// FEED-DEL-001: a delete also removes the reactions of the message.
    @Test func aDeleteRemovesTheReactionsOfTheMessage() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "a"))),
            persist: true
        )
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .reactionPlaced(messageId: "m1", participantId: "contact", emoji: "👍"),
            persist: true
        )

        #expect(try await bridge.updateFeed(roomId: "lobby", update: .deleted(messageId: "m1"), persist: true)
            == .applied)

        let reactionCount = try await fixture.storageFacade.databaseService.performRead { context in
            try context.count(for: CDChatMessageReaction.fetchRequest())
        }
        #expect(reactionCount == 0)
    }

    @Test func aProductCannotDeleteAMessageOfTheUser() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("mine"), roomId: "lobby")
        try await fixture.save(user)

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .deleted(messageId: user.messageId),
            persist: true
        ) == .refused(error: .notOwner))
        #expect(try await fixture.messages("lobby").map(\.content) == [.text("mine")])
    }

    @Test func aDeleteOfAMessageThatIsNotThereIsUnknown() async throws {
        let bridge = try await openRoom()

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .deleted(messageId: "m9"),
            persist: true
        ) == .refused(error: .unknownMessage))
    }

    // MARK: - Reactions

    /// FEED-REACT-002, FEED-REACT-003 and FEED-REACT-005: participants react to a message of the user, one row
    /// for each participant and emoji, and the same reaction twice keeps one row.
    @Test func reactionsOfProductParticipantsAddUpWithTheUser() async throws {
        let bridge = try await openRoom()
        let user = fixture.userMessage(.text("hi"), roomId: "lobby")
        try await fixture.save(user)

        for participant in ["product", "alice", "bob"] {
            _ = try await bridge.updateFeed(
                roomId: "lobby",
                update: .reactionPlaced(messageId: user.messageId, participantId: participant, emoji: "👍"),
                persist: true
            )
        }
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .reactionPlaced(messageId: user.messageId, participantId: "alice", emoji: "👍"),
            persist: true
        )
        #expect(try await reactions(of: user.messageId) == ["👍", "👍", "👍"])

        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .reactionRemoved(messageId: user.messageId, participantId: "bob", emoji: "👍"),
            persist: true
        )
        #expect(try await reactions(of: user.messageId) == ["👍", "👍"])
        #expect(try await fixture.messages("lobby").first?.reactions.allSatisfy {
            $0.origin == .chatExtension(fixture.productId)
        } == true)
    }

    /// FEED-REACT-004: removing a reaction that is not there is accepted and changes nothing.
    @Test func removingAReactionThatIsNotThereChangesNothing() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "hi"))),
            persist: true
        )

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .reactionRemoved(messageId: "m1", participantId: "contact", emoji: "👍"),
            persist: true
        ) == .applied)
        #expect(try await reactions(of: storedId("m1", in: fixture.chatId("lobby"))).isEmpty)
    }

    /// FEED-REACT-001 and the user check of the core rules, which the store repeats.
    @Test func aProductCannotReactAsTheUserOrToAMessageThatIsNotThere() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "hi"))),
            persist: true
        )

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .reactionPlaced(messageId: "m1", participantId: "user", emoji: "👍"),
            persist: true
        ) == .refused(error: .notOwner))
        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .reactionPlaced(messageId: "m9", participantId: "alice", emoji: "👍"),
            persist: true
        ) == .refused(error: .unknownMessage))
        #expect(try await reactions(of: storedId("m1", in: fixture.chatId("lobby"))).isEmpty)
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

        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .statusChanged(messageId: user.messageId, status: status),
            persist: true
        )

        #expect(try await fixture.messages("lobby").first?.status == stored)
    }

    /// The host keeps the read state of a product message, so a status for it changes nothing.
    @Test func aStatusLeavesAProductMessageAlone() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "hi"))),
            persist: true
        )

        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .statusChanged(messageId: "m1", status: .read),
            persist: true
        )

        #expect(try await fixture.messages("lobby").first?.status == .incoming(.new))
        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .statusChanged(messageId: "m9", status: .read),
            persist: true
        ) == .refused(error: .unknownMessage))
    }

    // MARK: - Transactions

    /// ADAPT-TXN-001: the decision and the writes share one Core Data transaction. An edit that fails after it
    /// replaced the body leaves no partial state: the outcome is a host failure, the message keeps its body, and a
    /// later update does not save the half-written edit.
    @Test func aFailedUpdateRollsBackEveryWriteOfItsTransaction() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "draft"))),
            persist: true
        )
        // A row of another room holds the id of the edit row of m1, so the edit fails at its last write.
        _ = try await fixture.context.createRoom(for: fixture.bot, roomId: "other", name: "Other", icon: nil)
        let stored = storedId("m1", in: fixture.chatId("lobby"))
        try await fixture.save(fixture.userMessage(
            .text("elsewhere"),
            roomId: "other",
            id: Chat.ProductMessageId.editRecord(of: stored)
        ))

        await #expect(throws: ChatProductFeedStoreError.self) {
            _ = try await bridge.updateFeed(
                roomId: "lobby",
                update: .edited(messageId: "m1", body: .text(text: "final"), editedAt: 1_700_000_000_500),
                persist: true
            )
        }
        _ = try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m2", body: .text(text: "next"))),
            persist: true
        )

        #expect(try await fixture.messages("lobby").map(\.content) == [.text("draft"), .text("next")])
        #expect(try await fixture.messages("other").map(\.content) == [.text("elsewhere")])
    }

    // MARK: - Rooms

    /// FEED-ROOM-003: a room that is gone by the time the store writes answers `UnknownRoom`, also when the core
    /// read the room as one that the host stores.
    @Test func anUpdateForARoomThatDoesNotExistIsRefusedAsUnknownRoom() async throws {
        let bridge = await fixture.bridge()

        for persist in [true, false] {
            #expect(try await bridge.updateFeed(
                roomId: "gone",
                update: .statusChanged(messageId: "m1", status: .sent),
                persist: persist
            ) == .refused(error: .unknownRoom))
        }
    }

    /// FEED-PERSIST-001: a room that the product keeps stores nothing, also for an update that the host would
    /// refuse.
    @Test func anUpdateThatIsNotKeptStoresNothing() async throws {
        let bridge = try await openRoom()

        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .new(message("m1", body: .text(text: "hi"))),
            persist: false
        ) == .applied)
        #expect(try await bridge.updateFeed(
            roomId: "lobby",
            update: .deleted(messageId: "m9"),
            persist: false
        ) == .applied)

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

    func reactions(of storedId: String) async throws -> [String] {
        try await fixture.messages("lobby").first { $0.messageId == storedId }?.reactions.map(\.emoji) ?? []
    }
}

/// The id under which the store keeps a pushed message, written out in the format the core pins
/// (`<chat key>/<message id>`), so a change of that format fails here too.
private func storedId(_ productMessageId: String, in chatId: Chat.Id) -> Chat.MessageId {
    "\(chatId.rawRepresentation)/\(productMessageId)"
}
