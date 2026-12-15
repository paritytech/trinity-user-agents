import Foundation
import Testing
import TrUAPIHost
@testable import polkadot_app

/// `post_message` into a product room stores the message only in a room that exists when the message is written,
/// so a room created again under the same id never shows a post that a delete overtook.
struct ProductRoomPostTests {
    private let fixture = ProductRoomFixture()

    @Test func aPostToAnExistingRoomIsStoredInTheRoom() async throws {
        let bridge = try await openRoom()

        let messageId = try await bridge.postMessage(roomId: "lobby", content: .text(text: "hi"), alt: nil)

        let stored = try await fixture.messages("lobby")
        #expect(stored.map(\.messageId) == [messageId])
        #expect(stored.map(\.content) == [.text("hi")])
    }

    @Test func aPostToARoomThatWasNeverCreatedIsAnUnknownRoom() async throws {
        let bridge = await fixture.bridge()

        await #expect(throws: ChatRoomError.self) {
            _ = try await bridge.postMessage(roomId: "lobby", content: .text(text: "hi"), alt: nil)
        }
        #expect(try await fixture.storedChat("lobby") == nil)
        #expect(try await fixture.messages("lobby").isEmpty)
    }

    @Test func aPostAfterADeleteDoesNotShowInTheRoomCreatedAgain() async throws {
        let bridge = try await openRoom()
        _ = try await bridge.deleteRoom(roomId: "lobby")

        await #expect(throws: ChatRoomError.self) {
            _ = try await bridge.postMessage(roomId: "lobby", content: .text(text: "late"), alt: nil)
        }
        _ = try await openRoom()

        #expect(try await fixture.messages("lobby").isEmpty)
    }

    /// Either order of a post and a delete leaves no message for the room created again: a post that commits first
    /// goes with the room, and a post that commits second finds no room.
    @Test func aPostThatRacesADeleteDoesNotShowInTheRoomCreatedAgain() async throws {
        let bridge = try await openRoom()

        async let postError = failure {
            try await bridge.postMessage(roomId: "lobby", content: .text(text: "racing"), alt: nil)
        }
        async let delete = bridge.deleteRoom(roomId: "lobby")
        let error = await postError
        _ = try await delete

        if let error {
            #expect(error is ChatRoomError)
        }
        _ = try await openRoom()

        #expect(try await fixture.messages("lobby").isEmpty)
    }
}

private extension ProductRoomPostTests {
    func openRoom() async throws -> RustChatExecutionBridge {
        _ = try await fixture.context.createRoom(for: fixture.bot, roomId: "lobby", name: "Lobby", icon: nil)
        return await fixture.bridge()
    }

    func failure(of post: () async throws -> String) async -> Error? {
        do {
            _ = try await post()
            return nil
        } catch {
            return error
        }
    }
}
