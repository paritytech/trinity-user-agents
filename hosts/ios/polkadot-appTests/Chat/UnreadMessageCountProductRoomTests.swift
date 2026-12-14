import Foundation
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The app badge counts the `UnreadCount` badges that products set for their rooms. The notification extension
/// reads it from the plain columns of the preview, which the store writes with the bytes of the core.
struct UnreadMessageCountProductRoomTests {
    private let fixture = ProductRoomFixture()

    @Test func theBadgeOfAProductRoomCounts() async throws {
        try await createRoom("dm-1", badge: .unreadCount(count: 3))
        try await createRoom("dm-2", badge: .unreadCount(count: 2))

        #expect(try await service().totalUnreadBadgeMessageCount() == 5)
    }

    @Test func aRoomWhoseHostCountsKeepsItsRowsAndARoomWithItsOwnBadgeDoesNot() async throws {
        try await createRoom("home", badge: nil)
        try await createRoom("own", badge: .unreadCount(count: 1))
        _ = try await fixture.surface.sendMessage(.text("welcome"), roomId: "home")
        _ = try await fixture.surface.sendMessage(.text("hello"), roomId: "own")

        #expect(try await service().totalUnreadBadgeMessageCount() == 2)
    }

    /// An image badge counts nothing, and it takes the place of the rows of its room.
    @Test func aRoomWithAnImageBadgeCountsNothing() async throws {
        try await createRoom("image", badge: .image(icon: .bulletin("bafkreiexamplecid")))
        _ = try await fixture.surface.sendMessage(.text("hello"), roomId: "image")

        #expect(try await service().totalUnreadBadgeMessageCount() == 0)
    }

    @Test func theStreamFollowsTheBadgeOfAProductRoom() async throws {
        try await createRoom("dm-1", badge: .unreadCount(count: 1))
        let counts = service().totalUnreadBadgeMessageCountStream()
        var iterator = counts.makeAsyncIterator()

        #expect(try await iterator.next() == 1)

        try await fixture.context.setRoomPreview(for: fixture.bot, roomId: "dm-1", preview: preview(.unreadCount(count: 4)))
        #expect(try await iterator.next() == 4)

        try await fixture.context.setRoomPreview(for: fixture.bot, roomId: "dm-1", preview: preview(.unreadCount(count: 0)))
        #expect(try await iterator.next() == 0)
    }

    @Test func theTotalSkipsRowsOfRoomsWithTheirOwnBadge() {
        let rows = [
            UnreadBadgeRow(messageId: "1", groupingId: "a", chatIdentifier: "person"),
            UnreadBadgeRow(messageId: "2", groupingId: "a", chatIdentifier: "person"),
            UnreadBadgeRow(messageId: "3", groupingId: "c", chatIdentifier: "own")
        ]
        let rooms = [
            UnreadBadgeRoom(chatIdentifier: "own", setsOwnBadge: true, productCount: 7),
            UnreadBadgeRoom(chatIdentifier: "image", setsOwnBadge: true, productCount: nil)
        ]

        #expect(UnreadMessageCountService.badgeTotal(rows: rows, rooms: rooms) == 8)
    }
}

private extension UnreadMessageCountProductRoomTests {
    func service() -> UnreadMessageCountService {
        UnreadMessageCountService(databaseService: fixture.storageFacade.databaseService)
    }

    func preview(_ badge: ChatRoomBadge?) -> ChatRoomPreview {
        ChatRoomPreview(
            timestamp: nil,
            badge: badge,
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: false,
            activity: nil
        )
    }

    func createRoom(_ roomId: String, badge: ChatRoomBadge?) async throws {
        _ = try await fixture.context.createRoom(for: fixture.bot, roomId: roomId, name: roomId, icon: nil)
        try await fixture.context.setRoomPreview(for: fixture.bot, roomId: roomId, preview: preview(badge))
    }
}
