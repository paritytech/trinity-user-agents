import Foundation
import AsyncExtensions
@testable import polkadot_app

/// Records the chat calls `RustChatExecutionBridge` makes. Conforms to the
/// narrow port rather than the whole native api, so no binding is needed.
final class RecordingChatMessaging: ProductChatMessaging, @unchecked Sendable {
    var roomsToReturn: [Chat.RoomMetadata] = []
    /// The room stream ends before it yields a list, as a cancelled subscription does.
    var endsRoomListWithoutRooms = false

    private(set) var subscribeRoomsCallCount = 0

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
