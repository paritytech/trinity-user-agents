import AsyncExtensions
import Foundation
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

struct RustChatExecutionBridgeTests {
    private func makeBridge(api: any ProductChatMessaging) async -> RustChatExecutionBridge {
        await RustChatExecutionBridge(
            dependencies: MainActor.run { makeChatBridgeDependencies() },
            chatMessaging: api
        )
    }

    @Test func productRoomWritesAreRejected() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)

        await #expect(throws: HostRejection.self) {
            try await bridge.createRoom(roomId: "r", name: "n", icon: "i")
        }
        await #expect(throws: HostRejection.self) {
            try await bridge.postMessage(roomId: "r", content: .text(text: "hi"), alt: nil)
        }
        await #expect(throws: HostRejection.self) {
            try await bridge.postMessage(
                roomId: "r",
                content: .custom(ChatCustomMessage(messageType: "t", payload: Data([1]))),
                alt: "Week 12 results"
            )
        }
        await #expect(throws: HostRejection.self) {
            try await bridge.setRoomFooter(roomId: "r", footer: .empty)
        }
    }

    @Test func registerBotIsRejected() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)

        await #expect(throws: HostRejection.self) {
            try await bridge.registerBot(botId: "b", name: "n", icon: "i")
        }
    }

    @Test func listRoomsReadsTheCurrentRooms() async throws {
        let api = RecordingChatMessaging()
        api.roomsToReturn = [Chat.RoomMetadata(chatRelativeId: "stored", name: "Room", icon: nil)]
        let bridge = await makeBridge(api: api)

        let rooms = try await bridge.listRooms()

        #expect(rooms.map(\.roomId) == ["stored"])
        #expect(rooms.map(\.participatingAs) == [.roomHost])
        #expect(api.subscribeRoomsCallCount == 1)
    }

    @Test func listRoomsReportsNoRoomsWhenTheApiHasNone() async throws {
        let api = RecordingChatMessaging()
        api.roomsToReturn = []
        let bridge = await makeBridge(api: api)

        #expect(try await bridge.listRooms().isEmpty)
    }

    /// The core checks each room change against this list, so an empty answer
    /// would refuse a room that exists as unknown.
    @Test func listRoomsFailsWhenTheRoomListEndsWithoutAList() async throws {
        let api = RecordingChatMessaging()
        api.endsRoomListWithoutRooms = true
        let bridge = await makeBridge(api: api)

        await #expect(throws: HostRejection.self) {
            try await bridge.listRooms()
        }
    }
}
