import Foundation
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The Chat Extension v2 room requests of the rust chat bridge reach the chat store.
struct RustChatExecutionBridgeRoomTests {
    private let api = RecordingChatMessaging()

    @Test func theConfigurationOfARoomIsTheStoredOneOrTheDefault() async throws {
        let bridge = await makeBridge()
        api.roomsToReturn = [roomInfo("r")]
        #expect(try await bridge.room(roomId: "r") == .hosted(config: .hostDefault))

        api.declarations = declarations(config: encodeChatRoomConfig(config: wireConfig, layout: .wire))
        #expect(try await bridge.room(roomId: "r") == .hosted(config: wireConfig))

        // Bytes that hold no configuration read as not declared.
        api.declarations = declarations(config: Data([1]))
        #expect(try await bridge.room(roomId: "r") == .hosted(config: .hostDefault))
    }

    /// The core reads `.unknown` as a room that the product never created. A room that is not in the store, or that
    /// is gone by the time its configuration is read, must answer `.unknown` and not a host failure.
    @Test func aRoomThatDoesNotExistIsUnknown() async throws {
        let bridge = await makeBridge()
        api.roomsToReturn = [roomInfo("gone")]
        api.unknownRooms = ["gone"]

        #expect(try await bridge.room(roomId: "r") == .unknown)
        #expect(try await bridge.room(roomId: "gone") == .unknown)
    }

    /// The configuration arrives with the room, in one call, so the room never has a configuration that the
    /// product did not declare.
    @Test func aConfigurationReachesTheStoreWithItsRoom() async throws {
        let bridge = await makeBridge()

        _ = try await bridge.createRoom(roomId: "r", name: "Lobby", icon: nil, config: wireConfig)

        #expect(api.createdRooms.isEmpty)
        #expect(api.roomRequests.map(\.roomId) == ["r"])
        #expect(api.roomRequests.map(\.config) == [wireConfig])
    }

    /// A room of a product built against the earlier client has the default configuration.
    @Test func aRoomCreatedWithoutAConfigurationKeepsTheDefault() async throws {
        let bridge = await makeBridge()

        _ = try await bridge.createRoom(roomId: "r", name: "Lobby", icon: nil, config: .hostDefault)

        #expect(api.roomRequests.map(\.config) == [ChatRoomConfig.hostDefault])
    }

    /// The native chat draws no description, so the host keeps the name, the icon and the placeholder and drops
    /// the description. The room keeps a new icon in the text form of the icon of `createRoom`.
    @Test func metadataKeepsTheNameTheIconAndThePlaceholder() async throws {
        let bridge = await makeBridge()

        #expect(try await bridge.setRoomMetadata(
            roomId: "r",
            metadata: ChatRoomMetadata(name: "Lobby", description: "Weekly game", icon: .keep, placeholder: nil)
        ) == .applied)
        #expect(try await bridge.setRoomMetadata(
            roomId: "r",
            metadata: ChatRoomMetadata(
                name: "Plain",
                description: nil,
                icon: .set(.inline(Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]))),
                placeholder: "No games yet"
            )
        ) == .applied)
        #expect(try await bridge.setRoomMetadata(
            roomId: "r",
            metadata: ChatRoomMetadata(name: "Bare", description: nil, icon: .remove, placeholder: nil)
        ) == .applied)

        #expect(api.roomMetadata == [
            .init(roomId: "r", name: "Lobby", icon: .keep, placeholder: nil),
            .init(
                roomId: "r",
                name: "Plain",
                icon: .replace("data:image/png;base64,iVBORw0KGgo="),
                placeholder: "No games yet"
            ),
            .init(roomId: "r", name: "Bare", icon: .replace(nil), placeholder: nil)
        ])
    }

    @Test(arguments: PreviewCase.all)
    func eachPreviewVariantReachesTheStore(_ previewCase: PreviewCase) async throws {
        let bridge = await makeBridge()

        #expect(try await bridge.setRoomPreview(roomId: "r", preview: previewCase.wire) == .applied)
        #expect(api.roomPreviews.map(\.preview) == [previewCase.wire])
    }

    /// The store keeps the preview in the bytes of the core, and its plain parts in the columns that the app
    /// badge reads.
    @Test(arguments: PreviewCase.all)
    func eachPreviewKeepsItsBytesAndItsColumns(_ previewCase: PreviewCase) {
        let update = Chat.RoomPreviewUpdate(chatId: .chatExtension("game.dot", roomId: "r"), preview: previewCase.wire)

        #expect(update.preview == previewCase.stored)
        #expect(update.storedPreview.flatMap { decodeChatRoomPreview(bytes: $0, layout: .wire) } == previewCase.wire)
    }

    /// A room whose preview bytes an earlier build wrote reads its preview from the columns. Without a last
    /// message, that is the preview that the product sent.
    @Test(arguments: PreviewCase.all)
    func theColumnsGiveBackThePreviewWithoutALastMessage(_ previewCase: PreviewCase) {
        #expect(previewCase.stored.wireValue == previewCase.wire)
    }

    /// `delete_room` is idempotent, so a room that is gone already is not an error (ROOM-DEL-001).
    @Test func deletingARoomThatIsGoneSucceeds() async throws {
        let bridge = await makeBridge()

        #expect(try await bridge.deleteRoom(roomId: "gone") == .applied)
        #expect(try await bridge.deleteRoom(roomId: "r") == .applied)

        #expect(api.deletedRoomIds == ["gone", "r"])
    }

    /// The core decides each feed update through this host's store, so the bridge says it serves one and passes
    /// the read, the write and their answers through.
    @Test func aFeedReadAndWriteReachTheStoreAndAnswerAsItDoes() async throws {
        let bridge = await makeBridge()
        let read = ChatFeedRead(messageId: "m1", replyTo: nil)
        let apply = ChatFeedApply(
            read: read,
            expected: ChatFeedSnapshot(room: nil),
            write: .delete(storedId: "m1"),
            update: .deleted(messageId: "m1")
        )
        api.feedApplyOutcome = .changed(current: ChatFeedSnapshot(room: nil))

        #expect(bridge.servesFeed)
        #expect(try await bridge.readFeed(roomId: "r", read: read) == ChatFeedSnapshot(room: nil))
        #expect(try await bridge.applyFeed(roomId: "r", apply: apply) == .changed(current: ChatFeedSnapshot(room: nil)))
        #expect(api.feedReads.map(\.read) == [read])
        #expect(api.feedApplies.map(\.apply) == [apply])
    }

    /// The text input is the default footer, so the store keeps none for it (`chatRoomFooterWrite`).
    @Test func theTextInputFooterClearsTheStoredFooter() async throws {
        let bridge = await makeBridge()

        try await bridge.setRoomFooter(roomId: "r", footer: .textInput)
        try await bridge.setRoomFooter(roomId: "r", footer: .empty)

        #expect(api.roomFooters.map(\.footer) == [nil, .empty])
    }

    @Test func everyOtherRequestRefusesARoomThatDoesNotExist() async {
        let bridge = await makeBridge()
        api.unknownRooms = ["gone"]

        await #expect(throws: ChatRoomError.self) {
            _ = try await bridge.setRoomMetadata(
                roomId: "gone",
                metadata: ChatRoomMetadata(name: "x", description: nil, icon: .keep, placeholder: nil)
            )
        }
        await #expect(throws: ChatRoomError.self) {
            _ = try await bridge.setRoomPreview(roomId: "gone", preview: PreviewCase.all[0].wire)
        }
    }

    @Test func aRequestWithoutARoomIsRefused() async {
        let bridge = await makeBridge()

        await #expect(throws: HostRejection.self) {
            _ = try await bridge.createRoom(roomId: "", name: "x", icon: nil, config: .hostDefault)
        }
        await #expect(throws: HostRejection.self) { _ = try await bridge.deleteRoom(roomId: "") }
        #expect(api.roomRequests.isEmpty)
    }
}

/// One `set_room_preview` request and the preview that the store keeps for it.
struct PreviewCase: CustomTestStringConvertible, Sendable {
    let testDescription: String
    let wire: ChatRoomPreview
    let stored: Chat.RoomPreview

    static let all: [PreviewCase] = [
        PreviewCase(
            testDescription: "host defaults",
            wire: ChatRoomPreview(
                timestamp: nil,
                badge: nil,
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 0,
                pinned: false,
                activity: nil
            ),
            stored: .hostDefault
        ),
        PreviewCase(
            testDescription: "a timestamp",
            wire: ChatRoomPreview(
                timestamp: 1_700_000_000_000,
                badge: nil,
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 0,
                pinned: false,
                activity: nil
            ),
            stored: .init(
                timestamp: 1_700_000_000_000,
                badge: .hostDefault,
                unseenReaction: false,
                pinned: false,
                activity: nil
            )
        ),
        PreviewCase(
            testDescription: "count badge",
            wire: ChatRoomPreview(
                timestamp: nil,
                badge: .unreadCount(count: 4),
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 0,
                pinned: false,
                activity: nil
            ),
            stored: .init(
                timestamp: nil,
                badge: .unreadCount(4),
                unseenReaction: false,
                pinned: false,
                activity: nil
            )
        ),
        PreviewCase(
            testDescription: "zero count badge",
            wire: ChatRoomPreview(
                timestamp: nil,
                badge: .unreadCount(count: 0),
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 0,
                pinned: false,
                activity: nil
            ),
            stored: .init(
                timestamp: nil,
                badge: .unreadCount(0),
                unseenReaction: false,
                pinned: false,
                activity: nil
            )
        ),
        PreviewCase(
            testDescription: "unseen reaction",
            wire: ChatRoomPreview(
                timestamp: nil,
                badge: nil,
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 1,
                pinned: false,
                activity: nil
            ),
            stored: .init(
                timestamp: nil,
                badge: .hostDefault,
                unseenReaction: true,
                pinned: false,
                activity: nil
            )
        ),
        PreviewCase(
            testDescription: "image badge",
            wire: ChatRoomPreview(
                timestamp: nil,
                badge: .image(icon: .bulletin("bafkreiexamplecid")),
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 0,
                pinned: false,
                activity: nil
            ),
            stored: .init(
                timestamp: nil,
                badge: .image("bafkreiexamplecid"),
                unseenReaction: false,
                pinned: false,
                activity: nil
            )
        ),
        PreviewCase(
            testDescription: "pinned with an ongoing activity",
            wire: ChatRoomPreview(
                timestamp: nil,
                badge: nil,
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 0,
                pinned: true,
                activity: ChatRoomActivity(text: "Ben is typing", ongoing: true)
            ),
            stored: .init(
                timestamp: nil,
                badge: .hostDefault,
                unseenReaction: false,
                pinned: true,
                activity: Chat.RoomActivity(text: "Ben is typing", ongoing: true)
            )
        )
    ]
}

private extension RustChatExecutionBridgeRoomTests {
    var wireConfig: ChatRoomConfig {
        ChatRoomConfig(productSource: true, reactionDetails: true)
    }

    func makeBridge() async -> RustChatExecutionBridge {
        await RustChatExecutionBridge(
            dependencies: MainActor.run { makeChatBridgeDependencies() },
            chatMessaging: api
        )
    }

    func roomInfo(_ roomId: String) -> Chat.RoomMetadata {
        Chat.RoomMetadata(chatRelativeId: roomId, name: nil, icon: nil)
    }

    func declarations(config: Data?) -> Chat.RoomDeclarations {
        Chat.RoomDeclarations(
            config: config,
            configGeneration: 1,
            storedPreview: nil,
            preview: .hostDefault,
            placeholder: nil
        )
    }
}
