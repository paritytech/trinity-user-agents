import Foundation
import AsyncExtensions
@testable import polkadot_app

/// Records the chat calls `RustChatExecutionBridge` makes. Conforms to the
/// narrow port rather than the whole native api, so no binding is needed.
final class RecordingChatMessaging: ProductChatMessaging, @unchecked Sendable {
    var createRoomStatus: Chat.RoomCreationStatus = .new
    var roomsToReturn: [Chat.RoomMetadata] = []
    /// The room stream ends before it yields a list, as a cancelled subscription does.
    var endsRoomListWithoutRooms = false
    var sendMessageError: Error?

    private(set) var sentMessages: [Chat.LocalMessage.Content] = []
    private(set) var sentRoomIds: [String] = []
    private(set) var createdRooms: [Chat.RoomMetadata] = []
    private(set) var roomFooters: [(roomId: String, footer: Chat.RoomFooter)] = []
    private(set) var subscribeRoomsCallCount = 0

    func sendMessage(_ content: Chat.LocalMessage.Content, roomId: String) async throws -> String {
        if let sendMessageError { throw sendMessageError }
        sentMessages.append(content)
        sentRoomIds.append(roomId)
        return "msg-\(sentMessages.count)"
    }

    func createRoom(roomId: String, name: String?, icon: String?) async throws -> Chat.RoomCreationStatus {
        createdRooms.append(Chat.RoomMetadata(chatRelativeId: roomId, name: name, icon: icon))
        return createRoomStatus
    }

    func setRoomFooter(roomId: String, footer: Chat.RoomFooter) async throws {
        roomFooters.append((roomId, footer))
    }

    func subscribeRooms() async throws -> AnyAsyncSequence<[Chat.RoomMetadata]> {
        subscribeRoomsCallCount += 1
        let rooms = roomsToReturn
        let endsWithoutRooms = endsRoomListWithoutRooms
        return AsyncStream<[Chat.RoomMetadata]> { continuation in
            if !endsWithoutRooms {
                continuation.yield(rooms)
            }
            continuation.finish()
        }.eraseToAnyAsyncSequence()
    }
}
