import Foundation
import SubstrateSdk
import SubstrateSdkExt
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The chat list applies the declarations of the products with the core rules (`chatListRow`, `chatListOrder`).
/// The ids in the names of the tests are the cases of the shared Option B acceptance list.
struct ChatListRowsTests {
    /// LIST-ORDER-001: the pinned rooms come first, newest first.
    @Test func pinnedRoomsComeFirstAndGoByTheirTimestamp() {
        let chats = [
            room("a", preview: preview(timestamp: 300)),
            room("b", preview: preview(timestamp: 100, pinned: true)),
            room("c", preview: preview(timestamp: 200, pinned: true))
        ]

        #expect(ChatListRows.apply(to: chats).map(\.chatId.roomId) == ["c", "b", "a"])
    }

    /// LIST-ORDER-002: a room without a preview timestamp sorts by its newest stored message.
    @Test func aRoomWithoutATimestampSortsByItsNewestMessage() {
        let chats = [
            room("b", preview: preview(timestamp: 400)),
            room("a", preview: preview(), message: message(timestamp: 500, order: 1))
        ]

        #expect(ChatListRows.apply(to: chats).map(\.chatId.roomId) == ["a", "b"])
    }

    /// The declared timestamp wins over a newer stored message of the same room, as the contract says.
    @Test func theDeclaredTimestampWinsOverANewerMessage() {
        let chats = [
            room("declared", preview: preview(timestamp: 100), message: message(timestamp: 900, order: 9)),
            room("other", preview: preview(), message: message(timestamp: 500, order: 5))
        ]

        #expect(ChatListRows.apply(to: chats).map(\.chatId.roomId) == ["other", "declared"])
    }

    /// LIST-BADGE-001: no declared badge keeps the host count.
    @Test func withoutABadgeTheRowKeepsTheHostCount() throws {
        let row = try #require(ChatListRows.apply(to: [room("a", preview: preview(), hostUnread: 4)]).first)

        #expect(row.unreadDisplayMessageCount == 4)
        #expect(row.roomListDecoration?.badgeImage == nil)
    }

    /// LIST-BADGE-002: a declared count replaces the host count, and zero shows no badge.
    @Test(arguments: [(UInt32(7), 7), (0, 0)])
    func aDeclaredCountReplacesTheHostCount(declared: UInt32, shown: Int) throws {
        let chat = room("a", preview: preview(badge: .unreadCount(count: declared)), hostUnread: 2)

        #expect(try #require(ChatListRows.apply(to: [chat]).first).unreadDisplayMessageCount == shown)
    }

    /// LIST-BADGE-003: an inline image badge shows its image in place of the count.
    @Test func anImageBadgeShowsItsImage() throws {
        let image = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
        let chat = room("a", preview: preview(badge: .image(icon: .inline(image))), hostUnread: 2)

        let row = try #require(ChatListRows.apply(to: [chat]).first)

        #expect(row.roomListDecoration?.badgeImage == image)
        #expect(row.unreadDisplayMessageCount == 0)
    }

    /// The row draws the declared last message, and the unseen reaction of the preview.
    @Test func theRowDrawsTheDeclaredLastMessage() throws {
        let declared = ChatPreviewMessage(
            messageId: "p1",
            origin: ChatMessageOrigin(participantId: "product"),
            timestamp: 700,
            body: .text(text: "Your turn"),
            status: .delivered,
            replyTo: nil,
            editedAt: nil,
            request: false
        )
        var withMessage = preview()
        withMessage.lastMessage = declared
        withMessage.unseenReactions = 1

        let row = try #require(ChatListRows.apply(to: [room("a", preview: withMessage)]).first)

        #expect(row.message?.content == .text("Your turn"))
        #expect(row.message?.timestamp == 700)
        #expect(row.hasIncomingReaction)
    }

    /// A room whose preview bytes an earlier build wrote keeps its preview: the columns give the badge and the
    /// pin, and its stored last message stays the line.
    @Test func aRoomOfAnEarlierBuildKeepsItsPreview() throws {
        let legacyMessage = Chat.RoomPreviewMessage(
            messageId: "m1",
            status: .incoming(.seen),
            timestamp: 1_000,
            content: .text("from before"),
            relatedMessages: []
        )
        let legacyBytes = try Data([Chat.RoomPreviewMessage.legacyStoredVersion]) + legacyMessage.scaleEncoded()
        let columns = Chat.RoomPreview(
            timestamp: nil,
            badge: .unreadCount(3),
            unseenReaction: false,
            pinned: true,
            activity: nil
        )
        let chat = room("legacy", declarations: Chat.RoomDeclarations(
            config: nil,
            configGeneration: 0,
            storedPreview: legacyBytes,
            preview: columns,
            placeholder: nil
        ))

        let rows = ChatListRows.apply(to: [room("newer", preview: preview(timestamp: 5_000)), chat])

        #expect(rows.map(\.chatId.roomId) == ["legacy", "newer"])
        #expect(rows.first?.unreadDisplayMessageCount == 3)
        #expect(rows.first?.message?.content == .text("from before"))
    }

    /// A chat without declarations keeps its order by its newest message and its own counts.
    @Test func aChatWithoutDeclarationsKeepsItsHostFacts() throws {
        let chats = [
            room("product", preview: preview(), message: message(timestamp: 100, order: 1)),
            room("plain", declarations: nil, message: message(timestamp: 200, order: 2), hostUnread: 5)
        ]

        let rows = ChatListRows.apply(to: chats)

        #expect(rows.map(\.chatId.roomId) == ["plain", "product"])
        #expect(rows.first?.unreadDisplayMessageCount == 5)
        #expect(rows.first?.roomListDecoration == nil)
    }
}

private extension ChatListRowsTests {
    func preview(
        timestamp: UInt64? = nil,
        badge: ChatRoomBadge? = nil,
        pinned: Bool = false
    ) -> ChatRoomPreview {
        ChatRoomPreview(
            timestamp: timestamp,
            badge: badge,
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: pinned,
            activity: nil
        )
    }

    func message(timestamp: Chat.Timestamp, order: UInt64) -> Chat.LocalMessage {
        Chat.LocalMessage(
            messageId: UUID().uuidString,
            chatId: .chatExtension("game.dot", roomId: "any"),
            origin: .chatExtension("game.dot"),
            creationSource: .localDevice,
            status: .incoming(.seen),
            timestamp: timestamp,
            content: .text("hi"),
            reactions: [],
            compactionId: nil,
            relatedMessages: [],
            order: order
        )
    }

    func room(
        _ roomId: String,
        preview: ChatRoomPreview,
        message: Chat.LocalMessage? = nil,
        hostUnread: Int = 0
    ) -> Chat.LocalModel {
        let update = Chat.RoomPreviewUpdate(chatId: .chatExtension("game.dot", roomId: roomId), preview: preview)
        let declarations = Chat.RoomDeclarations(
            config: nil,
            configGeneration: 0,
            storedPreview: update.storedPreview,
            preview: update.preview,
            placeholder: nil
        )
        return room(roomId, declarations: declarations, message: message, hostUnread: hostUnread)
    }

    func room(
        _ roomId: String,
        declarations: Chat.RoomDeclarations?,
        message: Chat.LocalMessage? = nil,
        hostUnread: Int = 0
    ) -> Chat.LocalModel {
        Chat.LocalModel(
            peer: .chatExtension("game.dot", roomId: roomId),
            message: message,
            unreadDisplayMessageCount: hostUnread,
            hasIncomingReaction: false,
            createdAt: nil,
            roomMetadata: nil,
            roomDeclarations: declarations
        )
    }
}
