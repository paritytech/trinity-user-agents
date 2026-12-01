import Foundation
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The Chat Extension v2 room requests of the rust chat bridge reach the chat store as Swift domain values.
struct RustChatExecutionBridgeRoomTests {
    private let api = RecordingChatMessaging()

    @Test func theConfigurationOfARoomIsTheStoredOneOrTheDefault() async throws {
        let bridge = await makeBridge()
        api.roomsToReturn = [roomInfo("r")]
        #expect(try await bridge.room(roomId: "r") == .hosted(config: .hostDefault))

        api.declarations = declarations(config: config)
        #expect(try await bridge.room(roomId: "r") == .hosted(config: wireConfig))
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

    /// The core refuses a change to a room that the product reaches as a bot with `NotRoomHost`. A bot room has no
    /// configuration, so the bridge answers `.bot` without reading one, also when the store keeps none for it.
    @Test func aBotRoomIsABotRoom() async throws {
        let bridge = await makeBridge()
        api.roomsToReturn = [RoomInfo(roomId: "lobby", name: nil, icon: nil, participation: .bot)]
        api.unknownRooms = ["lobby"]

        #expect(try await bridge.room(roomId: "lobby") == .bot)
    }

    /// The configuration arrives with the room, in one call, so the room never has a configuration that the
    /// product did not declare.
    @Test func aConfigurationReachesTheStoreWithItsRoom() async throws {
        let bridge = await makeBridge()

        _ = try await bridge.createRoom(roomId: "r", name: "Lobby", icon: "", config: wireConfig)

        #expect(api.createdRooms.map(\.roomId) == ["r"])
        #expect(api.roomConfigs.map(\.roomId) == ["r"])
        #expect(api.roomConfigs.map(\.config) == [config])
    }

    /// A room of a product built against the earlier client has the default configuration.
    @Test func aRoomCreatedWithoutAConfigurationKeepsTheDefault() async throws {
        let bridge = await makeBridge()

        _ = try await bridge.createRoom(roomId: "r", name: "Lobby", icon: "")

        #expect(api.roomConfigs.map(\.config) == [Chat.RoomConfig.hostDefault])
    }

    /// The native chat draws no description, so the host keeps the name, the icon and the placeholder and drops
    /// the description. No icon keeps the current icon, and an empty icon removes it, as in `createRoom`.
    @Test func metadataKeepsTheNameTheIconAndThePlaceholder() async throws {
        let bridge = await makeBridge()

        #expect(try await bridge.setRoomMetadata(
            roomId: "r",
            metadata: ChatRoomMetadata(name: "Lobby", description: "Weekly game", icon: nil, placeholder: nil)
        ) == .applied)
        #expect(try await bridge.setRoomMetadata(
            roomId: "r",
            metadata: ChatRoomMetadata(
                name: "Plain",
                description: nil,
                icon: "data:image/png;base64,iVBO",
                placeholder: "No games yet"
            )
        ) == .applied)
        #expect(try await bridge.setRoomMetadata(
            roomId: "r",
            metadata: ChatRoomMetadata(name: "Bare", description: nil, icon: "", placeholder: nil)
        ) == .applied)

        #expect(api.roomMetadata == [
            .init(roomId: "r", name: "Lobby", icon: .keep, placeholder: nil),
            .init(
                roomId: "r",
                name: "Plain",
                icon: .replace("data:image/png;base64,iVBO"),
                placeholder: "No games yet"
            ),
            .init(roomId: "r", name: "Bare", icon: .replace(nil), placeholder: nil)
        ])
    }

    @Test(arguments: PreviewCase.all)
    func eachPreviewVariantReachesTheStore(_ previewCase: PreviewCase) async throws {
        let bridge = await makeBridge()

        #expect(try await bridge.setRoomPreview(roomId: "r", preview: previewCase.wire) == .applied)
        #expect(api.roomPreviews.map(\.preview) == [previewCase.stored])
    }

    /// `delete_room` is idempotent, so a room that is gone already is not an error.
    @Test func deletingARoomThatIsGoneSucceeds() async throws {
        let bridge = await makeBridge()
        api.unknownRooms = ["gone"]

        #expect(try await bridge.deleteRoom(roomId: "gone") == .applied)
        #expect(try await bridge.deleteRoom(roomId: "r") == .applied)

        #expect(api.deletedRoomIds == ["r"])
    }

    @Test func everyOtherRequestRefusesARoomThatDoesNotExist() async {
        let bridge = await makeBridge()
        api.unknownRooms = ["gone"]

        await #expect(throws: ChatRoomError.self) {
            _ = try await bridge.setRoomMetadata(
                roomId: "gone",
                metadata: ChatRoomMetadata(name: "x", description: nil, icon: nil, placeholder: nil)
            )
        }
        await #expect(throws: ChatRoomError.self) {
            _ = try await bridge.setRoomPreview(roomId: "gone", preview: PreviewCase.all[0].wire)
        }
    }

    @Test func aRequestWithoutARoomIsRefused() async {
        let bridge = await makeBridge()

        await #expect(throws: HostRejection.self) {
            _ = try await bridge.createRoom(roomId: "", name: "x", icon: "", config: .hostDefault)
        }
        await #expect(throws: HostRejection.self) { _ = try await bridge.deleteRoom(roomId: "") }
        #expect(api.roomConfigs.isEmpty)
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
                lastMessage: nil,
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
                lastMessage: nil,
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
                lastMessage: nil,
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
                lastMessage: nil,
                unseenReaction: true,
                pinned: false,
                activity: nil
            )
        ),
        PreviewCase(
            testDescription: "image badge",
            wire: ChatRoomPreview(
                timestamp: nil,
                badge: .image(icon: "https://example.com/badge.png"),
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 0,
                pinned: false,
                activity: nil
            ),
            stored: .init(
                timestamp: nil,
                badge: .image("https://example.com/badge.png"),
                lastMessage: nil,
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
                lastMessage: nil,
                unseenReaction: false,
                pinned: true,
                activity: Chat.RoomActivity(text: "Ben is typing", ongoing: true)
            )
        )
    ]
}

private extension RustChatExecutionBridgeRoomTests {
    var config: Chat.RoomConfig {
        Chat.RoomConfig(productSource: true, reactionDetails: true)
    }

    var wireConfig: ChatRoomConfig {
        ChatRoomConfig(productSource: true, reactionDetails: true)
    }

    func makeBridge() async -> RustChatExecutionBridge {
        await RustChatExecutionBridge(
            dependencies: MainActor.run { makeChatBridgeDependencies() },
            chatMessaging: api
        )
    }

    func roomInfo(_ roomId: String) -> RoomInfo {
        RoomInfo(roomId: roomId, name: nil, icon: nil, participation: .roomHost)
    }

    func declarations(config: Chat.RoomConfig?) -> Chat.RoomDeclarations {
        Chat.RoomDeclarations(config: config, configGeneration: 1, preview: .hostDefault, placeholder: nil)
    }
}
