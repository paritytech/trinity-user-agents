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

    func createRoom(roomId: String, name: String, icon: String) async throws -> ChatRoomRegistrationStatus {
        logger.debug("[truapi:chat-bridge] createRoom \(roomId)")
        // Same validation `postMessage` applies: an empty id names no room, and
        // the chat identifier built from it would be malformed.
        guard let roomId = roomId.nilIfEmpty else {
            throw HostRejection.Rejected(reason: "a chat room needs an id")
        }

        let status = try await chatMessaging.createRoom(
            roomId: roomId,
            name: name.nilIfEmpty,
            icon: icon.nilIfEmpty
        )
        return switch status {
        case .new: .new
        case .exists: .exists
        }
    }

    /// The room and the configuration that the product declares for it arrive in one call, and the store keeps
    /// both in one transaction. The room keeps the configuration across restarts, also when it exists. A
    /// configuration that this host cannot keep throws `HostChatCreateRoomError.UnsupportedConfig` before
    /// anything is written.
    func createRoom(
        roomId: String,
        name: String,
        icon: ImageSource?,
        config: ChatRoomConfig
    ) async throws -> ChatRoomRegistrationStatus {
        logger.debug("[truapi:chat-bridge] createRoom \(roomId) with a configuration")
        let request = try Chat.RoomCreationRequest(
            roomId: requireRoomId(roomId),
            name: name.nilIfEmpty,
            icon: chatRoomIconText(icon: icon).nilIfEmpty,
            config: config
        )

        return switch try await chatMessaging.createRoom(request) {
        case .new: .new
        case .exists: .exists
        }
    }

    func registerBot(botId: String, name _: String, icon _: String) async throws -> ChatBotRegistrationStatus {
        logger.debug("[truapi:chat-bridge] registerBot \(botId) -> rejecting")
        // No native bot registry; the container leaves it unimplemented too.
        throw HostRejection.Rejected(reason: "bot registration is not supported by this host")
    }

    func postMessage(roomId: String, content: ChatMessageContent, alt: String?) async throws -> String {
        // Message bodies are user content and this logger has a file destination
        // on testnet builds: log the variant, never the payload.
        logger.debug("[truapi:chat-bridge] postMessage \(roomId) \(content.variantName)")
        // This bridge validates product input whatever the core does upstream: a
        // roomless body lands in the bot's default chat, which no `RenderContext`
        // can name and so no renderer could ever draw.
        guard let roomId = roomId.nilIfEmpty else {
            throw HostRejection.Rejected(reason: "a chat message needs a room")
        }

        let message: Chat.LocalMessage.Content =
            switch content {
            case let .text(text):
                .text(text)
            case let .custom(custom):
                .customRendered(Chat.LocalMessage.Content.CustomRenderedData(
                    decoderId: MessageDecoderIdentifier.product.rawValue,
                    data: custom.payload,
                    identifier: custom.messageType,
                    alt: alt
                ))
            case .richText,
                 .actions,
                 .file,
                 .reaction,
                 .reactionRemoved:
                throw HostRejection.Rejected(reason: "this host renders text and custom messages only")
            }
        return try await chatMessaging.sendMessage(message, roomId: roomId)
    }

    func setRoomFooter(roomId: String, footer: ChatRoomFooter) async throws {
        logger.debug("[truapi:chat-bridge] setRoomFooter \(roomId)")
        guard let roomId = roomId.nilIfEmpty else {
            throw HostRejection.Rejected(reason: "a chat room needs an id")
        }

        // The text input is the default footer, so the store keeps no footer for it.
        let roomFooter: Chat.RoomFooter? =
            switch chatRoomFooterWrite(kind: chatRoomFooterKind(footer: footer)) {
            case .clear: nil
            case .store: Chat.RoomFooter(footer)
            }
        try await chatMessaging.setRoomFooter(roomId: roomId, footer: roomFooter)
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

    // MARK: - Chat Extension v2

    /// The core reads `.unknown` as a room that the product never created, so a room that is gone by the time its
    /// configuration is read answers `.unknown` too, never an error. A bot room has no configuration to read.
    func room(roomId: String) async throws -> ChatRoomState {
        guard let room = try await listRooms().first(where: { $0.roomId == roomId }) else { return .unknown }
        if room.participatingAs == .bot { return .bot }
        do {
            let declarations = try await chatMessaging.roomDeclarations(roomId: roomId)
            return .hosted(config: declarations.effectiveConfig)
        } catch ChatRoomError.unknownRoom {
            return .unknown
        }
    }

    // The core checked that the product hosts each room and screened every value. A room that is gone by now
    // answers `ChatRoomError.unknownRoom`, which the product receives as the reason of a rejection.

    func setRoomMetadata(roomId: String, metadata: ChatRoomMetadata) async throws -> ChatRoomChangeOutcome {
        logger.debug("[truapi:chat-bridge] setRoomMetadata \(roomId)")
        // The room keeps a new icon in the text form of the icon of `createRoom`.
        let icon: Chat.RoomIconChange =
            switch metadata.icon {
            case .keep: .keep
            case .remove: .replace(nil)
            case let .set(source): .replace(chatRoomIconText(icon: source).nilIfEmpty)
            }
        try await chatMessaging.setRoomMetadata(
            roomId: requireRoomId(roomId),
            name: metadata.name,
            icon: icon,
            placeholder: metadata.placeholder
        )
        return .applied
    }

    func setRoomPreview(roomId: String, preview: ChatRoomPreview) async throws -> ChatRoomChangeOutcome {
        try await chatMessaging.setRoomPreview(roomId: requireRoomId(roomId), preview: preview)
        return .applied
    }

    /// A delete of a room is idempotent: a room that is gone already is not an error.
    func deleteRoom(roomId: String) async throws -> ChatRoomChangeOutcome {
        logger.debug("[truapi:chat-bridge] deleteRoom \(roomId)")
        try await chatMessaging.deleteRoom(roomId: requireRoomId(roomId))
        return .applied
    }

    /// The core decides each feed update: it reads the room here and asks for the write it decided. A room that
    /// the product keeps stores nothing, and this host has no open-screen delivery for it yet.
    var servesFeed: Bool { true }

    func readFeed(roomId: String, read: ChatFeedRead) async throws -> ChatFeedSnapshot {
        try await chatMessaging.readFeed(roomId: requireRoomId(roomId), read: read)
    }

    func applyFeed(roomId: String, apply: ChatFeedApply) async throws -> ChatFeedApplyOutcome {
        try await chatMessaging.applyFeed(roomId: requireRoomId(roomId), apply: apply)
    }
}

private extension RustChatExecutionBridge {
    /// The core never sends an empty room id. The check keeps a broken call away from the chat store.
    func requireRoomId(_ roomId: String) throws -> String {
        guard let roomId = roomId.nilIfEmpty else {
            throw HostRejection.Rejected(reason: "a chat room needs an id")
        }
        return roomId
    }
}

extension Chat.RoomMetadata {
    /// The host only lists rooms it hosts for the product, never ones the product joined as a bot.
    func toChatRoom() -> ChatRoom {
        ChatRoom(roomId: chatRelativeId, participatingAs: .roomHost)
    }
}

private extension Chat.RoomFooter {
    init(_ footer: ChatRoomFooter) {
        switch footer {
        case .textInput: self = .textInput
        case .empty: self = .empty
        case let .card(card): self = .card(messageType: card.messageType, payload: card.payload)
        }
    }
}

private extension ChatMessageContent {
    var variantName: String {
        switch self {
        case .text: "text"
        case .richText: "richText"
        case .custom: "custom"
        case .actions: "actions"
        case .file: "file"
        case .reaction: "reaction"
        case .reactionRemoved: "reactionRemoved"
        }
    }
}
