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
    private(set) var roomPreviews: [(roomId: String, preview: Chat.RoomPreview)] = []
    struct RoomMetadataCall: Equatable {
        let roomId: String
        let name: String
        let icon: Chat.RoomIconChange
        let placeholder: String?
    }

    private(set) var roomMetadata: [RoomMetadataCall] = []
    private(set) var deletedRoomIds: [String] = []

    /// Rooms that every room call refuses with `ChatRoomError.unknownRoom`.
    var unknownRooms: Set<String> = []
    var declarations = Chat.RoomDeclarations(entity: nil)
    private(set) var roomConfigs: [(roomId: String, config: Chat.RoomConfig)] = []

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

    func deleteRoom(roomId: String) async throws {
        try requireRoom(roomId)
        deletedRoomIds.append(roomId)
    }

    func setRoomPreview(roomId: String, preview: Chat.RoomPreview) async throws {
        try requireRoom(roomId)
        roomPreviews.append((roomId, preview))
    }

    func setRoomMetadata(roomId: String, name: String, icon: Chat.RoomIconChange, placeholder: String?) async throws {
        try requireRoom(roomId)
        roomMetadata.append(RoomMetadataCall(roomId: roomId, name: name, icon: icon, placeholder: placeholder))
    }

    func roomDeclarations(roomId: String) async throws -> Chat.RoomDeclarations {
        try requireRoom(roomId)
        return declarations
    }

    func setRoomConfig(roomId: String, config: Chat.RoomConfig) async throws {
        try requireRoom(roomId)
        roomConfigs.append((roomId, config))
    }

    var feedError: Error?
    private(set) var feedUpdates: [(roomId: String, update: Chat.ProductFeedUpdate)] = []

    func applyFeedUpdate(roomId: String, update: Chat.ProductFeedUpdate) async throws {
        try requireRoom(roomId)
        if let feedError { throw feedError }
        feedUpdates.append((roomId, update))
    }

    private func requireRoom(_ roomId: String) throws {
        if unknownRooms.contains(roomId) { throw ChatRoomError.unknownRoom(roomId) }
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
