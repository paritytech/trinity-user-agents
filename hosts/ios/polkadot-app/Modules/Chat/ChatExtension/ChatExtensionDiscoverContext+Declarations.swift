import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import TrUAPIHost

/// The Chat Extension v2 declarations of a product room. Each request replaces one
/// declaration whole and keeps it across restarts, so the chat list draws the room without the worker.
protocol ChatProductRoomDeclaring {
    /// What the product declared for a room, or `ChatRoomError.unknownRoom`.
    func roomDeclarations(for chatBot: ChatExtensionBotProtocol, roomId: String) async throws -> Chat.RoomDeclarations

    /// Creates or resolves a room and keeps its configuration, in one transaction. Throws
    /// `HostChatCreateRoomError.UnsupportedConfig` before it writes anything for a configuration that this host
    /// cannot keep.
    func createRoom(
        for chatBot: ChatExtensionBotProtocol,
        request: Chat.RoomCreationRequest
    ) async throws -> Chat.RoomCreationStatus
}

extension Chat {
    /// A `create_room` of Chat Extension v2: the room and the configuration that its product declares.
    struct RoomCreationRequest {
        let roomId: String
        let name: String?
        let icon: String?
        let config: ChatRoomConfig
    }
}

/// What this host can keep of a room configuration. A room whose product keeps the messages needs a page cache
/// that this host does not have yet.
let chatHostRoomSupport = ChatHostRoomSupport(productSource: false, reactionDetails: true)

extension ChatExtensionDiscoverContext {
    func roomDeclarations(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String
    ) async throws -> Chat.RoomDeclarations {
        let chatId = Chat.Id.chatExtension(chatBot.identifier, roomId: roomId)

        let declarations = try await storageFacade.databaseService.performRead { context in
            let chat: CDChat? = try context.first(for: .chat(for: chatId.rawRepresentation))
            return chat.map { Chat.RoomDeclarations(entity: $0.roomMetadata) }
        }

        guard let declarations else {
            throw ChatRoomError.unknownRoom(roomId)
        }

        return declarations
    }

    /// The core decides the configuration (`chatRoomConfigDecision`) from the one that the store holds, in the
    /// transaction that creates the room. An unchanged configuration writes nothing, so an open room keeps its
    /// generation. A change of `productSource` discards the messages and the preview, so a room never shows the
    /// messages of the other store.
    func createRoom(
        for chatBot: ChatExtensionBotProtocol,
        request: Chat.RoomCreationRequest
    ) async throws -> Chat.RoomCreationStatus {
        let extensionId = chatBot.identifier

        return try await storageFacade.databaseService.performWrite { context in
            let chatId = Chat.Id.chatExtension(extensionId, roomId: request.roomId)
            let existing: CDChat? = try context.first(for: .chat(for: chatId.rawRepresentation))

            let decision = chatRoomConfigDecision(
                stored: existing?.roomMetadata?.config,
                requested: request.config,
                support: chatHostRoomSupport,
                layout: chatDeclarationsLayout
            )

            if case .unsupported = decision {
                throw HostChatCreateRoomError.UnsupportedConfig
            }

            let metadata = Chat.RoomMetadata(chatRelativeId: request.roomId, name: request.name, icon: request.icon)
            let (chat, status) = try Self.upsertRoom(chatId, metadata: metadata, in: context)

            if case let .store(config, discardHistory) = decision {
                if discardHistory {
                    try Self.discardHistory(of: chat, chatId: chatId, in: context)
                }

                let room = try chat.roomMetadata.mapOrThrow(ChatRoomError.unknownRoom(request.roomId))
                room.config = config
                room.configGeneration += 1
                chat.markRoomChanged()
            }

            return status
        }
    }
}

extension ChatExtensionDiscoverContext {
    /// The chat of a room that the product created, or `ChatRoomError.unknownRoom`.
    func requireRoom(of chatBot: ChatExtensionBotProtocol, roomId: String) async throws -> Chat.Id {
        let chatId = Chat.Id.chatExtension(chatBot.identifier, roomId: roomId)

        let existingChat = try await chatRepository
            .fetchOperation(by: { chatId.rawRepresentation }, options: RepositoryFetchOptions())
            .asyncExecute()

        guard existingChat != nil else {
            throw ChatRoomError.unknownRoom(roomId)
        }

        return chatId
    }

    func saveDeclaration<Update: ChatRoomDeclarationUpdating>(_ update: Update) async throws {
        let repository = storageFacade.createRepository(
            filter: nil,
            sortDescriptors: [],
            mapper: AnyCoreDataMapper(ChatRoomDeclarationUpdateMapper<Update>())
        )
        try await repository.saveOperation({ [update] }, { [] }).asyncExecute()
    }

    /// Creates the chat of a room, or updates the name and the icon of the room that exists.
    ///
    /// A product registers its room on every start and truapi has no call that updates one, so this is how a room
    /// placed before the product ran (`HostPlacedRoomPlacer`) gets its icon.
    static func upsertRoom(
        _ chatId: Chat.Id,
        metadata: Chat.RoomMetadata,
        in context: NSManagedObjectContext
    ) throws -> (CDChat, Chat.RoomCreationStatus) {
        if let chat: CDChat = try context.first(for: .chat(for: chatId.rawRepresentation)) {
            let current = try chat.roomMetadata.map { try ChatRoomMetadataEntityMapper().transform(entity: $0) }

            if current != metadata {
                let update = Chat.RoomMetadataUpdate(chatId: chatId, metadata: metadata)
                try ChatRoomMetadataUpdateMapper().populate(entity: chat, from: update, using: context)
            }

            return (chat, .exists)
        }

        let model = Chat.LocalModel.newChatWithRoom(
            extensionId: chatId.extensionId ?? "",
            roomId: metadata.chatRelativeId,
            roomMetadata: metadata
        )
        let chat = try context.insertNew(CDChat.self)
        try ChatModelMapper().populate(entity: chat, from: model, using: context)

        return (chat, .new)
    }
}

enum ChatRoomError: LocalizedError {
    case unknownRoom(String)

    var errorDescription: String? {
        switch self {
        case let .unknownRoom(roomId):
            "no chat room \(roomId)"
        }
    }
}

private extension ChatExtensionDiscoverContext {
    /// Removes the messages of a room with their reactions, edit rows, unread marks and extension history, and its
    /// preview. The room and its other declarations stay.
    static func discardHistory(of chat: CDChat, chatId: Chat.Id, in context: NSManagedObjectContext) throws {
        for message in (chat.messages as? Set<CDChatMessage>) ?? [] {
            context.delete(message)
        }

        for unread in (chat.unreadMessages as? Set<CDChatUnreadMessage>) ?? [] {
            context.delete(unread)
        }

        chat.lastDisplayMessage = nil

        let historyRequest: NSFetchRequest<CDChatExtensionHistory> = CDChatExtensionHistory.fetchRequest()
        historyRequest.predicate = .chatExtensionHistoryForChat(chatId)
        historyRequest.includesPropertyValues = false

        for history in try context.fetch(historyRequest) {
            context.delete(history)
        }

        if let room = chat.roomMetadata {
            Chat.RoomPreviewUpdate.cleared(chatId: chatId).apply(to: room)
        }
    }
}

private extension CDChat {
    /// An open room observes its chat, not the row of its room, so a change of the room marks the chat changed.
    func markRoomChanged() {
        let key = #keyPath(CDChat.roomMetadata)
        willChangeValue(forKey: key)
        didChangeValue(forKey: key)
    }
}

private extension Chat.RoomPreviewUpdate {
    /// No preview: the columns and the bytes of a room whose product declared none.
    static func cleared(chatId: Chat.Id) -> Self {
        Self(chatId: chatId, storedPreview: nil, preview: .hostDefault)
    }
}
