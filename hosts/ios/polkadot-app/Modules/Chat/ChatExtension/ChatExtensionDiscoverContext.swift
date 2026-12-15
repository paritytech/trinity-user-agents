import CoreData
import Foundation
import Keystore_iOS
import Operation_iOS
import AsyncExtensions
import AsyncAlgorithms
import Products
import TrUAPIHost

protocol ChatExtensionDiscoverContextProtocol: ChatProductRoomDeclaring, ChatProductFeedApplying {
    @discardableResult
    func sendNewMessage(
        from chatBot: ChatExtensionBotProtocol,
        newContent: Chat.LocalMessage.Content,
        messageDeliveryDelay: MessageDeliveryDelay
    ) async throws -> Chat.LocalMessage

    @discardableResult
    func sendNewMessage(
        to chatBot: ChatExtensionBotProtocol,
        newContent: Chat.LocalMessage.Content,
        messageDeliveryDelay: MessageDeliveryDelay
    ) async throws -> Chat.LocalMessage

    /// Stores a message of the bot in one of its rooms. Throws `ChatRoomError.unknownRoom` for a room that the
    /// store does not hold when the message is written.
    @discardableResult
    func sendNewMessage(
        from chatBot: ChatExtensionBotProtocol,
        roomId: String,
        newContent: Chat.LocalMessage.Content,
        messageDeliveryDelay: MessageDeliveryDelay
    ) async throws -> Chat.LocalMessage

    func createRoom(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        name: String?,
        icon: String?
    ) async throws -> Chat.RoomCreationStatus

    /// Keeps the footer of a room. Nil removes the stored footer, so the room shows the text input.
    func setRoomFooter(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        footer: Chat.RoomFooter?
    ) async throws

    /// Removes a room of the product with its messages and its declarations. Any other id changes nothing.
    func deleteRoom(for chatBot: ChatExtensionBotProtocol, roomId: String) async throws

    /// Replaces the name and the placeholder of a room and changes its icon. The native chat draws no description.
    func setRoomMetadata(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        name: String,
        icon: Chat.RoomIconChange,
        placeholder: String?
    ) async throws

    /// Replaces the chat-list preview of a room and leaves the rest of the room alone.
    func setRoomPreview(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        preview: ChatRoomPreview
    ) async throws

    func subscribeRooms(
        for chatBot: ChatExtensionBotProtocol
    ) async -> AnyAsyncSequence<[Chat.RoomMetadata]>

    func setWelcomeMessages(
        from chatBot: ChatExtensionBotProtocol,
        with builder: () -> [Chat.LocalMessage.Content]
    ) async throws

    func getMessages(
        of type: Chat.LocalMessage.Content.ContentType
    ) async throws -> [Chat.LocalMessage]

    func getMessagesByContentKey(
        _ contentKey: String,
        with chatBot: ChatExtensionBotProtocol?
    ) async throws -> [Chat.LocalMessage]

    func modifyMessageContent(
        messageId: Chat.MessageId,
        content: Chat.LocalMessage.Content
    ) async throws

    func hasResponse(
        from extension: any ChatExtending,
        with id: ChatExtension.ActionId
    ) async throws -> Bool

    func addActionResponse(
        _ response: String,
        action: ChatExtension.ActionId,
        delayDelivery: MessageDeliveryDelay,
        chatExtension: ChatExtending
    ) async throws

    func hasDeliveredWelcomeMessages(for chatBot: ChatExtensionBotProtocol) async -> Bool

    func markWelcomeMessagesDelivered(for chatBot: ChatExtensionBotProtocol) async
}

actor ChatExtensionDiscoverContext {
    let settings: SettingsManagerProtocol & ChatExtensionBotSettings
    let messageRepository: AnyDataProviderRepository<Chat.LocalMessage>
    let storageFacade: StorageFacadeProtocol
    let chatRepository: AnyDataProviderRepository<Chat.LocalModel>
    let roomFooterRepository: AnyDataProviderRepository<Chat.RoomFooterUpdate>
    let chatsProviderFactory: ChatContactDataProviderMaking
    let roomRemover: ChatRoomRemoving
    let messageOrderAllocator: ChatMessageOrderAllocating

    init(
        settings: SettingsManagerProtocol & ChatExtensionBotSettings,
        storageFacade: StorageFacadeProtocol,
        operationQueue: OperationQueue,
        logger: LoggerProtocol,
        messageOrderAllocator: ChatMessageOrderAllocating = FileChatMessageOrderAllocator.shared
    ) {
        self.settings = settings
        self.storageFacade = storageFacade
        self.messageOrderAllocator = messageOrderAllocator

        messageRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                mapper: AnyCoreDataMapper(ChatMessageEntityMapper(orderAllocator: messageOrderAllocator))
            )
        )

        chatRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                mapper: AnyCoreDataMapper(ChatModelMapper())
            )
        )

        roomFooterRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                mapper: AnyCoreDataMapper(ChatRoomFooterMapper())
            )
        )

        chatsProviderFactory = ChatContactDataProviderFactory(
            repositoryFactory: ChatContactRepositoryFactory(storageFacade: storageFacade),
            operationQueue: operationQueue,
            logger: logger
        )

        roomRemover = ChatRoomRemover(databaseService: storageFacade.databaseService)
    }
}

private extension ChatExtensionDiscoverContext {
    func createChatIfNeeded(with chatBot: ChatExtensionBotProtocol) async throws {
        guard !settings.hasWelcomeMessage(from: chatBot.identifier) else {
            // if welcome message is sent then chat should be there
            return
        }

        let chatId = Chat.Id.chatExtension(chatBot.identifier)

        let optChat = try await chatRepository
            .fetchOperation(by: { chatId.rawRepresentation }, options: RepositoryFetchOptions())
            .asyncExecute()

        guard optChat == nil else {
            return
        }

        let chat = Chat.LocalModel.newChatWithExtension(chatBot.identifier)
        try await chatRepository.saveOperation({ [chat] }, { [] }).asyncExecute()
    }
}

extension ChatExtensionDiscoverContext: ChatExtensionDiscoverContextProtocol {
    @discardableResult
    func sendNewMessage(
        from chatBot: ChatExtensionBotProtocol,
        newContent: Chat.LocalMessage.Content,
        messageDeliveryDelay: MessageDeliveryDelay
    ) async throws -> Chat.LocalMessage {
        await messageDeliveryDelay.delay()

        try await createChatIfNeeded(with: chatBot)

        let message = Chat.LocalMessage.newExtensionMessage(
            chatBot.identifier,
            content: newContent
        )

        try await messageRepository.saveOperation({ [message] }, { [] }).asyncExecute()

        return message
    }

    @discardableResult
    func sendNewMessage(
        to chatBot: ChatExtensionBotProtocol,
        newContent: Chat.LocalMessage.Content,
        messageDeliveryDelay: MessageDeliveryDelay
    ) async throws -> Chat.LocalMessage {
        await messageDeliveryDelay.delay()

        let newMessage = Chat.LocalMessage(
            messageId: UUID().uuidString,
            chatId: .chatExtension(chatBot.identifier),
            origin: .user,
            creationSource: .localDevice,
            status: .outgoing(.delivered),
            timestamp: Date().toChatTimestamp(),
            content: newContent,
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )

        try await messageRepository.saveOperation({ [newMessage] }, { [] }).asyncExecute()

        return newMessage
    }

    func setWelcomeMessages(
        from chatBot: ChatExtensionBotProtocol,
        with builder: () -> [Chat.LocalMessage.Content]
    ) async throws {
        guard !settings.hasWelcomeMessage(from: chatBot.identifier) else {
            return
        }
        try await createChatIfNeeded(with: chatBot)

        let messages = builder().enumerated().map { offset, content in
            Chat.LocalMessage(
                messageId: UUID().uuidString,
                chatId: .chatExtension(chatBot.identifier),
                origin: .chatExtension(chatBot.identifier),
                creationSource: .localDevice,
                status: .incoming(.new),
                timestamp: Date().toChatTimestamp() + UInt64(offset),
                content: content,
                reactions: [],
                compactionId: nil,
                relatedMessages: []
            )
        }

        try await messageRepository.saveOperation({ messages }, { [] }).asyncExecute()

        settings.markWelcomeMessageSent(from: chatBot.identifier)
    }

    func getMessages(
        of type: Chat.LocalMessage.Content.ContentType
    ) async throws -> [Chat.LocalMessage] {
        async let allMessages = try messageRepository.fetchAllOperation(with: RepositoryFetchOptions())
            .asyncExecute()
            .lazy
        return try await allMessages.filter { $0.content.contentType == type }
    }

    func getMessagesByContentKey(
        _ contentKey: String,
        with chatBot: ChatExtensionBotProtocol?
    ) async throws -> [Chat.LocalMessage] {
        let byContentKey = NSPredicate.messageByContentKey(contentKey)

        let filter: NSPredicate

        if let chatBot {
            let byChat = NSPredicate.localMessages(from: .chatExtension(chatBot.identifier))
            filter = NSCompoundPredicate(andPredicateWithSubpredicates: [byContentKey, byChat])
        } else {
            filter = byContentKey
        }

        let sortDescriptors = [
            NSSortDescriptor(
                key: #keyPath(CDChatMessage.timestamp),
                ascending: true
            )
        ]

        return try await storageFacade.createRepository(
            filter: filter,
            sortDescriptors: sortDescriptors,
            mapper: AnyCoreDataMapper(ChatMessageEntityMapper())
        )
        .fetchAllOperation(with: RepositoryFetchOptions())
        .asyncExecute()
    }

    func modifyMessageContent(
        messageId: Chat.MessageId,
        content: Chat.LocalMessage.Content
    ) async throws {
        guard
            let message = try await messageRepository.fetchOperation(
                by: { messageId },
                options: RepositoryFetchOptions()
            )
            .asyncExecute()
        else {
            return
        }

        try await messageRepository.saveOperation({ [message.replacingContent(content)] }, { [] }).asyncExecute()
    }

    func hasResponse(
        from extension: any ChatExtending,
        with id: ChatExtension.ActionId
    ) async throws -> Bool {
        settings.hasActionResponse(from: `extension`, for: id)
    }

    func addActionResponse(
        _ response: String,
        action: ChatExtension.ActionId,
        delayDelivery: MessageDeliveryDelay,
        chatExtension: ChatExtending
    ) async throws {
        await delayDelivery.delay()

        settings.mark(action: action, for: chatExtension)

        let newMessage = Chat.LocalMessage(
            messageId: UUID().uuidString,
            chatId: .chatExtension(chatExtension.identifier),
            origin: .user,
            creationSource: .localDevice,
            status: .outgoing(.delivered),
            timestamp: Date().toChatTimestamp(),
            content: .extensionActionResponse(response, action),
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )

        try await messageRepository.saveOperation({ [newMessage] }, { [] }).asyncExecute()
    }

    func hasDeliveredWelcomeMessages(for chatBot: ChatExtensionBotProtocol) async -> Bool {
        settings.hasWelcomeMessage(from: chatBot.identifier)
    }

    func markWelcomeMessagesDelivered(for chatBot: ChatExtensionBotProtocol) async {
        settings.markWelcomeMessageSent(from: chatBot.identifier)
    }

    // MARK: - Room Management

    func createRoom(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        name: String?,
        icon: String?
    ) async throws -> Chat.RoomCreationStatus {
        let chatId = Chat.Id.chatExtension(chatBot.identifier, roomId: roomId)
        let roomMetadata = Chat.RoomMetadata(chatRelativeId: roomId, name: name, icon: icon)

        return try await storageFacade.databaseService.performWrite { context in
            try Self.upsertRoom(chatId, metadata: roomMetadata, in: context).1
        }
    }

    func setRoomFooter(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        footer: Chat.RoomFooter?
    ) async throws {
        let chatId = Chat.Id.chatExtension(chatBot.identifier, roomId: roomId)

        let existingChat = try await chatRepository
            .fetchOperation(by: { chatId.rawRepresentation }, options: RepositoryFetchOptions())
            .asyncExecute()

        guard let existingChat else {
            throw RoomFooterError.unknownRoom(roomId)
        }

        guard existingChat.roomFooter != footer else {
            return
        }

        let update = Chat.RoomFooterUpdate(chatId: chatId, footer: footer)
        try await roomFooterRepository.saveOperation({ [update] }, { [] }).asyncExecute()
    }

    func deleteRoom(for chatBot: ChatExtensionBotProtocol, roomId: String) async throws {
        try await roomRemover.removeRoom(.chatExtension(chatBot.identifier, roomId: roomId))
    }

    func setRoomMetadata(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        name: String,
        icon: Chat.RoomIconChange,
        placeholder: String?
    ) async throws {
        let chatId = try await requireRoom(of: chatBot, roomId: roomId)
        try await saveDeclaration(
            Chat.RoomNameUpdate(chatId: chatId, name: name, icon: icon, placeholder: placeholder)
        )
    }

    func setRoomPreview(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        preview: ChatRoomPreview
    ) async throws {
        let chatId = try await requireRoom(of: chatBot, roomId: roomId)
        try await saveDeclaration(Chat.RoomPreviewUpdate(chatId: chatId, preview: preview))
    }

    func subscribeRooms(
        for chatBot: ChatExtensionBotProtocol
    ) async -> AnyAsyncSequence<[Chat.RoomMetadata]> {
        let predicate = NSPredicate.roomChatsForExtension(chatBot.identifier)
        return chatsProviderFactory
            .subscribeChatsWithPredicate(predicate)
            .map { chats in chats.compactMap(\.roomMetadata) }
            .eraseToAnyAsyncSequence()
    }

    @discardableResult
    func sendNewMessage(
        from chatBot: ChatExtensionBotProtocol,
        roomId: String,
        newContent: Chat.LocalMessage.Content,
        messageDeliveryDelay: MessageDeliveryDelay
    ) async throws -> Chat.LocalMessage {
        await messageDeliveryDelay.delay()

        let message = Chat.LocalMessage.newExtensionMessage(
            chatBot.identifier,
            roomId: roomId,
            content: newContent
        )
        let mapper = ChatMessageEntityMapper(orderAllocator: messageOrderAllocator)

        // The room check and the insert share one transaction, so a delete cannot commit between them.
        try await storageFacade.databaseService.performWrite { context in
            let chat: CDChat? = try context.first(for: .chat(for: message.chatId.rawRepresentation))
            guard chat != nil else {
                throw ChatRoomError.unknownRoom(roomId)
            }

            let entity = try context.insertNew(CDChatMessage.self)
            try mapper.populate(entity: entity, from: message, using: context)
        }

        return message
    }
}

enum RoomFooterError: LocalizedError {
    case unknownRoom(String)

    var errorDescription: String? {
        switch self {
        case let .unknownRoom(roomId):
            "no chat room \(roomId)"
        }
    }
}
