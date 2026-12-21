import Foundation
import FoundationExt
import TrUAPIHost

/// Per-execution bridge for the native Chat modality: a
/// ``RustProductExecutionBridge`` that also answers the rust core's
/// `ChatHostBridge` callbacks against the product's chat binding.
final class RustChatExecutionBridge: RustProductExecutionBridge, ChatHostBridge, @unchecked Sendable {
    private let chatMessaging: any ProductChatMessaging
    // The base class keeps `dependencies` private; hold on to the logger here.
    private let logger: LoggerProtocol

    init(dependencies: Dependencies, chatMessaging: any ProductChatMessaging) {
        self.chatMessaging = chatMessaging
        logger = dependencies.logger
        super.init(dependencies: dependencies)
    }

    func createRoom(roomId _: String, name _: String, icon _: String) async throws -> ChatRoomRegistrationStatus {
        throw HostRejection.Rejected(reason: "product room writes go through the chat store")
    }

    func registerBot(botId: String, name _: String, icon _: String) async throws -> ChatBotRegistrationStatus {
        logger.debug("[truapi:chat-bridge] registerBot \(botId) -> rejecting")
        // No native bot registry; the container leaves it unimplemented too.
        throw HostRejection.Rejected(reason: "bot registration is not supported by this host")
    }

    func postMessage(roomId _: String, content _: ChatMessageContent, alt _: String?) async throws -> String {
        throw HostRejection.Rejected(reason: "product room writes go through the chat store")
    }

    func setRoomFooter(roomId _: String, footer _: ChatRoomFooter) async throws {
        throw HostRejection.Rejected(reason: "product room writes go through the chat store")
    }

    func listRooms() async throws -> [ChatRoom] {
        logger.debug("[truapi:chat-bridge] listRooms")
        // The core checks the room of each room change against this list, so a
        // stream that ends before it lists the rooms is a failure: an empty list
        // would make the core answer `UnknownRoom` for a room that exists.
        for try await rooms in try await chatMessaging.subscribeRooms() {
            return rooms.map { $0.toChatRoom() }
        }
        throw HostRejection.Rejected(reason: "the chat room list ended before it listed the rooms")
    }
}

extension Chat.RoomMetadata {
    /// The host only lists rooms it hosts for the product, never ones the product joined as a bot.
    func toChatRoom() -> ChatRoom {
        ChatRoom(roomId: chatRelativeId, participatingAs: .roomHost)
    }
}
