import Foundation
import os
import AsyncExtensions
import TrUAPIHost

/// The chat calls a product's bot can make. All the core's chat bridge needs:
/// `ChatHostBridge`'s fourth callback, `registerBot`, is rejected outright.
///
/// A call about a room that the product did not create throws `ChatRoomError.unknownRoom`.
protocol ProductChatMessaging: Sendable {
    func sendMessage(_ content: Chat.LocalMessage.Content, roomId: String) async throws -> String
    func createRoom(roomId: String, name: String?, icon: String?) async throws -> Chat.RoomCreationStatus
    /// Chat Extension v2 `create_room`: the room and its configuration in one transaction.
    func createRoom(_ request: Chat.RoomCreationRequest) async throws -> Chat.RoomCreationStatus
    /// Nil removes the stored footer, so the room shows the text input.
    func setRoomFooter(roomId: String, footer: Chat.RoomFooter?) async throws
    func subscribeRooms() async throws -> AnyAsyncSequence<[Chat.RoomMetadata]>
    /// Chat Extension v2 `set_room_preview`.
    func setRoomPreview(roomId: String, preview: ChatRoomPreview) async throws
    /// Chat Extension v2 `delete_room`. An id of no room of the product changes nothing.
    func deleteRoom(roomId: String) async throws
    /// Chat Extension v2 `set_room_metadata`: the name, the icon and the placeholder of the room. The native chat
    /// draws no description.
    func setRoomMetadata(roomId: String, name: String, icon: Chat.RoomIconChange, placeholder: String?) async throws
    /// What the product declared for a room. The core reads the configuration before each change to a room.
    func roomDeclarations(roomId: String) async throws -> Chat.RoomDeclarations
    /// Chat Extension v2 `update_feed`: the room and the messages the core reads to decide one update. Throws only
    /// for a failure of the host.
    func readFeed(roomId: String, read: ChatFeedRead) async throws -> ChatFeedRoomSnapshot?
    /// Chat Extension v2 `update_feed`: the write the core decided, made only if the room still reads as the core
    /// read it. Throws only for a failure of the host.
    func applyFeed(roomId: String, apply: ChatFeedApply) async throws -> ChatFeedApplyOutcome
}

/// Serves those calls from a chat binding.
protocol BoundProductChatMessaging: ProductChatMessaging {
    var currentMessaging: ProductChatBinding? { get }

    /// Pacing applied before the write.
    var messageDeliveryDelay: MessageDeliveryDelay { get }
}

extension BoundProductChatMessaging {
    func sendMessage(_ content: Chat.LocalMessage.Content, roomId: String) async throws -> String {
        let (context, bot) = try requireMessaging()

        let chatMessage = try await context.sendNewMessage(
            from: bot,
            roomId: roomId,
            newContent: content,
            messageDeliveryDelay: messageDeliveryDelay
        )

        return chatMessage.messageId
    }

    func createRoom(roomId: String, name: String?, icon: String?) async throws -> Chat.RoomCreationStatus {
        let (context, bot) = try requireMessaging()
        return try await context.createRoom(for: bot, roomId: roomId, name: name, icon: icon)
    }

    func createRoom(_ request: Chat.RoomCreationRequest) async throws -> Chat.RoomCreationStatus {
        let (context, bot) = try requireMessaging()
        return try await context.createRoom(for: bot, request: request)
    }

    func setRoomFooter(roomId: String, footer: Chat.RoomFooter?) async throws {
        let (context, bot) = try requireMessaging()
        try await context.setRoomFooter(for: bot, roomId: roomId, footer: footer)
    }

    func subscribeRooms() async throws -> AnyAsyncSequence<[Chat.RoomMetadata]> {
        let (context, bot) = try requireMessaging()
        return await context.subscribeRooms(for: bot)
    }

    func setRoomPreview(roomId: String, preview: ChatRoomPreview) async throws {
        let (context, bot) = try requireMessaging()
        try await context.setRoomPreview(for: bot, roomId: roomId, preview: preview)
    }

    func deleteRoom(roomId: String) async throws {
        let (context, bot) = try requireMessaging()
        try await context.deleteRoom(for: bot, roomId: roomId)
    }

    func setRoomMetadata(roomId: String, name: String, icon: Chat.RoomIconChange, placeholder: String?) async throws {
        let (context, bot) = try requireMessaging()
        try await context.setRoomMetadata(for: bot, roomId: roomId, name: name, icon: icon, placeholder: placeholder)
    }

    func roomDeclarations(roomId: String) async throws -> Chat.RoomDeclarations {
        let (context, bot) = try requireMessaging()
        return try await context.roomDeclarations(for: bot, roomId: roomId)
    }

    func readFeed(roomId: String, read: ChatFeedRead) async throws -> ChatFeedRoomSnapshot? {
        let (context, bot) = try requireMessaging()
        return try await context.readFeed(for: bot, roomId: roomId, read: read)
    }

    func applyFeed(roomId: String, apply: ChatFeedApply) async throws -> ChatFeedApplyOutcome {
        let (context, bot) = try requireMessaging()
        return try await context.applyFeed(for: bot, roomId: roomId, apply: apply)
    }
}

private extension BoundProductChatMessaging {
    /// One read of the binding, so a rebind cannot tear the `context`/`bot` pair
    /// across two separate reads.
    func requireMessaging() throws -> (ChatExtensionDiscoverContextProtocol, any ChatExtensionBotProtocol) {
        let messaging = currentMessaging
        guard let context = messaging?.context else { throw ProductNativeApiError.messagesNotSupported }
        guard let bot = messaging?.bot else { throw ProductNativeApiError.chatBotMissing }
        return (context, bot)
    }
}

/// Holds the chat binding a product's runtime serves the core from. Bound while
/// the chat surface is alive and cleared on dispose.
/// The surface is one product's, and a product outlives any one runtime bound
/// to it: every emission of the product list builds fresh runtimes, and the one
/// that is kept is not always the one that was just built. A binding therefore
/// names its owner, and only that owner can clear it, so a runtime dropped
/// without ever starting cannot take the live one's chat down with it.
final class ProductChatSurface: BoundProductChatMessaging, @unchecked Sendable {
    /// No typing delay: the core's chat callbacks are synchronous and would hold a
    /// core dispatch thread for the whole delay.
    let messageDeliveryDelay: MessageDeliveryDelay = .immediate

    private struct Binding {
        let support: ProductChatBinding
        let owner: ObjectIdentifier
    }

    private let bound = OSAllocatedUnfairLock<Binding?>(initialState: nil)

    var currentMessaging: ProductChatBinding? {
        bound.withLock { $0?.support }
    }

    func bind(_ support: ProductChatBinding, owner: AnyObject) {
        bound.withLock { $0 = Binding(support: support, owner: ObjectIdentifier(owner)) }
    }

    /// Clears the binding only while `owner` still holds it.
    func unbind(owner: AnyObject) {
        let owner = ObjectIdentifier(owner)

        bound.withLock { binding in
            guard binding?.owner == owner else { return }

            binding = nil
        }
    }
}
