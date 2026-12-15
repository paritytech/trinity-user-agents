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

    @Test func createRoomMapsRegistrationStatus() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)

        api.createRoomStatus = .new
        #expect(try await bridge.createRoom(roomId: "r", name: "n", icon: "i") == .new)

        api.createRoomStatus = .exists
        #expect(try await bridge.createRoom(roomId: "r", name: "n", icon: "i") == .exists)
    }

    /// Empty name and icon mean "unset" to the native api, not empty strings.
    @Test func createRoomNormalisesEmptyFields() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)
        _ = try await bridge.createRoom(roomId: "r", name: "", icon: "")
        _ = try await bridge.createRoom(roomId: "r2", name: "kept", icon: "icon")

        #expect(api.createdRooms == [
            Chat.RoomMetadata(chatRelativeId: "r", name: nil, icon: nil),
            Chat.RoomMetadata(chatRelativeId: "r2", name: "kept", icon: "icon")
        ])
    }

    /// A room the product drives through actions alone asks for an empty footer,
    /// and can ask for the text input back.
    @Test func setRoomFooterForwardsTheFooter() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)
        try await bridge.setRoomFooter(roomId: "r", footer: .empty)
        try await bridge.setRoomFooter(roomId: "r", footer: .textInput)

        // The text input is the default footer, so the store keeps none for it.
        #expect(api.roomFooters.map(\.footer) == [.empty, nil])
        #expect(api.roomFooters.map(\.roomId) == ["r", "r"])
    }

    @Test func setRoomFooterForwardsADockedCard() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)

        try await bridge.setRoomFooter(
            roomId: "r",
            footer: .card(ChatCustomMessage(messageType: "register", payload: Data([1])))
        )

        #expect(api.roomFooters.map(\.footer) == [.card(messageType: "register", payload: Data([1]))])
    }

    @Test func setRoomFooterRejectsAnEmptyRoom() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)

        await #expect(throws: HostRejection.self) {
            try await bridge.setRoomFooter(roomId: "", footer: .empty)
        }
        #expect(api.roomFooters.isEmpty)
    }

    @Test func postMessageForwardsTextAndCustomOnly() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)

        let messageId = try await bridge.postMessage(roomId: "r", content: .text(text: "hi"), alt: nil)
        #expect(messageId == "msg-1")

        _ = try await bridge.postMessage(
            roomId: "r",
            content: .custom(ChatCustomMessage(messageType: "t", payload: Data([1]))),
            alt: "Week 12 results"
        )

        #expect(api.sentMessages == [
            .text("hi"),
            .customRendered(Chat.LocalMessage.Content.CustomRenderedData(
                decoderId: MessageDecoderIdentifier.product.rawValue,
                data: Data([1]),
                identifier: "t",
                alt: "Week 12 results"
            ))
        ])
        #expect(api.sentRoomIds == ["r", "r"])

        await #expect(throws: HostRejection.self) {
            try await bridge.postMessage(
                roomId: "r",
                content: .reaction(ChatReaction(messageId: "m", emoji: "x")),
                alt: nil
            )
        }
        #expect(api.sentMessages.count == 2)
    }

    /// A failing surface must surface as a rejection, not a silent success.
    @Test func postMessageRejectsWhenTheSurfaceFails() async throws {
        let api = RecordingChatMessaging()
        api.sendMessageError = ProductNativeApiError.messagesNotSupported
        let bridge = await makeBridge(api: api)

        await #expect(throws: ProductNativeApiError.self) {
            try await bridge.postMessage(roomId: "r", content: .text(text: "hi"), alt: nil)
        }
    }

    /// A roomless body cannot be named by a `RenderContext`, so nothing could
    /// ever draw it: refuse the post rather than file it under the bot's
    /// default chat.
    @Test func postMessageRejectsAnEmptyRoom() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)

        await #expect(throws: HostRejection.self) {
            try await bridge.postMessage(roomId: "", content: .text(text: "hi"), alt: nil)
        }
        #expect(api.sentMessages.isEmpty)
    }

    /// The same validation `postMessage` applies: an empty id names no room.
    @Test func createRoomRejectsAnEmptyRoom() async throws {
        let api = RecordingChatMessaging()
        let bridge = await makeBridge(api: api)

        await #expect(throws: HostRejection.self) {
            try await bridge.createRoom(roomId: "", name: "n", icon: "")
        }
        #expect(api.createdRooms.isEmpty)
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
