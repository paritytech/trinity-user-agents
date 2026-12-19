import Foundation
import os
import Operation_iOS
import AsyncExtensions
import AsyncAlgorithms
import PolkadotUI
import Keystore_iOS
import Foundation_iOS
import TrUAPIHost

protocol ChatEngineProtocol {
    func subscribe() async throws -> AsyncExtensions.AnyAsyncSequence<ChatFeed>
    func sendUserMessage(with content: Chat.LocalMessage.Content) async throws
    func storedMessage(withId messageId: Chat.MessageId) async throws -> Chat.LocalMessage?
    func markAsSeen(messageIds: Set<Chat.MessageId>, reactionMessageIds: Set<Chat.MessageId>) async throws
    /// Whether the chat tells its peer of each message the user saw, rather than of the newest one.
    var reportsSeenPerMessage: Bool { get }
    func leaveChat() async throws
    func blockUser() async throws
    func unblockUser() async throws
    func acceptChatRequest() async throws
    func declineChatRequest() async throws
    func cancelChatRequest() async throws
    func chatMetadataStream() -> AnyAsyncSequence<ChatMetadata?>
    func removalReason() async -> ChatRemovalReason
    func footerStream() async throws -> AnyAsyncSequence<(any HashableContentConfiguration)?>?
    /// What to tell the user each time the product of the room refuses something they did, or nil for a chat
    /// whose product hears of nothing the user does.
    func refusalNotices() -> AsyncStream<String>?
    func processAction(_ action: Chat.Action) async
    /// Toggles the user's reaction in a room whose product keeps its messages, where the core applies the toggle.
    /// False for any other room: the caller sends the reaction changes itself.
    func toggleProductKeptReaction(messageId: Chat.MessageId, emoji: String) async -> Bool
    /// Deletes a message of the user in a room whose product keeps its messages. Does nothing in any other room.
    func deleteProductKeptMessage(messageId: Chat.MessageId) async
    /// Asks for the page before the window of a room that pages.
    func loadOlderMessages() async
    /// Asks for the pages after the window of a room that pages.
    func loadNewerMessages() async
    /// Pages until the window holds the message. False when the room does not page, or has no such message.
    func jump(to messageId: Chat.MessageId) async -> Bool
    /// Sends a message of the user that failed again under its id. False when the room has no such message or its
    /// failure does not allow it.
    func retryFailedSend(messageId: Chat.MessageId) async -> Bool
    /// Drops a message of the user that failed. False when the room has no such message.
    func discardFailedSend(messageId: Chat.MessageId) async -> Bool
    /// Sends the text of a message of the user that failed again as a new message, then drops the failed one.
    /// False when nothing went.
    func sendFailedTextAgain(messageId: Chat.MessageId) async -> Bool
}

enum ChatEngineError: Error {
    case missingChat
    case readOnlyChat
}

enum ChatRemovalReason {
    case requestCancelled
    case other
}

final class ChatEngine {
    let historyRepository: AnyDataProviderRepository<ChatExtension.ProcessingHistory>
    let messageProviderFactory: ChatMessageDataProviderMaking
    let messageRepository: AnyDataProviderRepository<Chat.LocalMessage>
    let messageStatusUpdateRepository: AnyDataProviderRepository<Chat.ChatMessageStatusUpdate>
    let attachmentsUpdateRepository: AnyDataProviderRepository<Chat.AttachmentUploadingUpdate>
    let chatProvider: ChatContactDataProviderMaking
    let chatRepository: AnyDataProviderRepository<Chat.LocalModel>
    let chatExtensionRegistry: ChatExtensionsRegistering
    let settings: SettingsManagerProtocol & ChatExtensionBotSettings
    let chatId: Chat.Id
    let chatRequestContext: ChatRequestEngineContext
    let leaveChatService: LeaveChatServicing
    let blockUserService: BlockUserServicing
    let seenReceiptService: SeenReceiptSending
    let logger: LoggerProtocol
    let roomStoreProvider: ProductChatStoreProvider
    let productKeptScreen = ProductKeptScreen()

    init(
        chatId: Chat.Id,
        chatRequestContext: ChatRequestEngineContext,
        chatExtensionRegistry: ChatExtensionsRegistering,
        messageProviderFactory: ChatMessageDataProviderMaking,
        chatProvider: ChatContactDataProviderMaking,
        storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        settings: SettingsManagerProtocol & ChatExtensionBotSettings,
        leaveChatService: LeaveChatServicing,
        blockUserService: BlockUserServicing,
        seenReceiptService: SeenReceiptSending,
        logger: LoggerProtocol = Logger.shared,
        roomStoreProvider: ProductChatStoreProvider = .shared
    ) {
        self.chatId = chatId
        self.chatRequestContext = chatRequestContext
        self.chatExtensionRegistry = chatExtensionRegistry
        self.messageProviderFactory = messageProviderFactory
        self.settings = settings
        self.leaveChatService = leaveChatService
        self.blockUserService = blockUserService
        self.seenReceiptService = seenReceiptService
        self.chatProvider = chatProvider
        self.logger = logger
        self.roomStoreProvider = roomStoreProvider

        historyRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: .chatExtensionHistoryForChat(chatId),
                sortDescriptors: [],
                mapper: AnyCoreDataMapper(ChatExtensionProcessingHistoryMapper())
            )
        )

        messageRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: .localMessages(from: chatId),
                sortDescriptors: [],
                mapper: AnyCoreDataMapper(ChatMessageEntityMapper())
            )
        )

        attachmentsUpdateRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: nil,
                sortDescriptors: [],
                mapper: AnyCoreDataMapper(AttachmentUploadingMapper())
            )
        )

        messageStatusUpdateRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: nil,
                sortDescriptors: [],
                mapper: AnyCoreDataMapper(ChatMessageStatusUpdateMapper())
            )
        )

        chatRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: nil,
                sortDescriptors: [],
                mapper: AnyCoreDataMapper(ChatModelMapper())
            )
        )
    }
}

extension ChatEngine: ChatEngineProtocol {
    func subscribe() async throws -> AsyncExtensions.AnyAsyncSequence<ChatFeed> {
        if let ref = rustRoomRef {
            let store = try roomStoreProvider.store()
            let reservation = productKeptScreen.reserve()
            let room = try await store.openProductKeptRoom(productId: ref.productId, roomId: ref.roomId)
            if let room, !productKeptScreen.show(room, reservation: reservation) {
                throw CancellationError()
            }
            return productRoomFeed(ref: ref, opened: room, store: store)
        }
        if roomStoreProvider.isReadOnlyRoom(chatId) {
            return messageProviderFactory.subscribeChatMessages(chatId)
                .map { ChatFeed.complete($0) }
                .eraseToAnyAsyncSequence()
        }

        let chatProcessingHistory = try await historyRepository.fetchAllOperation(
            with: RepositoryFetchOptions()
        )
        .asyncExecute()

        let processingContext = makeProcessingContext(history: chatProcessingHistory)
        let messageSequence = messageProviderFactory.subscribeChatMessages(chatId)
            .handleEvents(onElement: { messages in
                let extensions = self.chatExtensionRegistry.getExtensions(for: self.chatId)

                for message in messages {
                    await processingContext.processOncePerSession(message) { message in
                        for chatExtension in extensions {
                            let isProcessed = await processingContext.hasProcessed(
                                messageId: message.messageId,
                                extensionId: chatExtension.identifier
                            )

                            let result = await chatExtension.process(
                                message: message,
                                lastProcessingOutcome: isProcessed ? .previouslyProcessed : .firstEncounter,
                                context: processingContext
                            )

                            await processingContext.noteProcessingResult(
                                messageId: message.messageId,
                                extensionId: chatExtension.identifier,
                                result: result
                            )
                        }
                    }
                }

                await processingContext.flushChatExtensionHistory()
            })

        seenReceiptService.scheduleSeenReceipt(for: chatId)

        return await combineLatest(
            messageSequence,
            processingContext.messageOverridesSequence
        )
        .map { messages, overrides in
            ChatFeed.complete(messages.map { overrides.applyOverrides(to: $0) })
        }
        .eraseToAnyAsyncSequence()
    }

    func storedMessage(withId messageId: Chat.MessageId) async throws -> Chat.LocalMessage? {
        if let room = productKeptScreen.room {
            return room.message(withId: messageId)
        }
        if let ref = rustRoomRef {
            let store = try roomStoreProvider.store()
            return try await store.message(productId: ref.productId, roomId: ref.roomId, messageId: messageId)
        }

        return try await messageRepository.fetchOperation(by: { messageId }, options: .init()).asyncExecute()
    }

    func sendUserMessage(with content: Chat.LocalMessage.Content) async throws {
        if roomStoreProvider.isReadOnlyRoom(chatId) {
            throw ChatEngineError.readOnlyChat
        }
        if let context = productKeptScreen.actionContext() {
            try await sendUserMessage(content, in: context)
            return
        }
        if let ref = rustRoomRef {
            try await sendUserMessage(content, to: ref)
            return
        }

        if await chatRequestContext.hasPendingRequest() {
            try await chatRequestContext.submitPendingOutgoingRequest(with: content)
        } else {
            try await sendUserMessageToExistingChat(with: content)
        }
    }

    var reportsSeenPerMessage: Bool {
        rustRoomRef != nil
    }

    func markAsSeen(messageIds: Set<Chat.MessageId>, reactionMessageIds: Set<Chat.MessageId>) async throws {
        if roomStoreProvider.isReadOnlyRoom(chatId) {
            return
        }
        if let room = productKeptScreen.room {
            room.markSeen(Array(messageIds.union(reactionMessageIds)))
            return
        }
        if let ref = rustRoomRef {
            guard !messageIds.isEmpty || !reactionMessageIds.isEmpty else { return }
            let store = try roomStoreProvider.store()
            try await store.markMessagesSeen(
                productId: ref.productId,
                roomId: ref.roomId,
                messageIds: Array(messageIds),
                reactionMessageIds: Array(reactionMessageIds)
            )
            return
        }

        let updates = messageIds.map { Chat.ChatMessageStatusUpdate(messageId: $0, status: .incoming(.seen)) }

        guard !updates.isEmpty else {
            return
        }

        try await messageStatusUpdateRepository.saveOperation({ updates }, { [] }).asyncExecute()

        seenReceiptService.scheduleSeenReceipt(for: chatId)
    }

    func chatMetadataStream() -> AnyAsyncSequence<ChatMetadata?> {
        chatProvider
            .subscribeChat(by: chatId)
            .map { [weak self, chatExtensionRegistry] optChat in
                if let chat = optChat {
                    await self?.chatRequestContext.resetPendingOutgoingRequest()
                    await self?.chatRequestContext.rememberIncomingRequest(of: chat)

                    return chat.chatMetadata(using: chatExtensionRegistry)
                } else {
                    return await self?.chatRequestContext.chatMetadataForPendingRequest()
                }
            }
            .removeDuplicates()
            .eraseToAnyAsyncSequence()
    }

    func removalReason() async -> ChatRemovalReason {
        await chatRequestContext.removalReason()
    }

    func refusalNotices() -> AsyncStream<String>? {
        guard let ref = rustRoomRef, let store = try? roomStoreProvider.store() else {
            return nil
        }
        let refusals = store.refusals(productId: ref.productId, roomId: ref.roomId)
        // A room whose product keeps its messages hears its refusals from the actions the screen sends, not from
        // the store.
        let productKeptRefusals = productKeptScreen.refusalNotices()
        return AsyncStream { continuation in
            let forwarding = Task {
                await withTaskGroup(of: Void.self) { group in
                    group.addTask {
                        for await refusal in refusals {
                            continuation.yield(refusal.notice)
                        }
                    }
                    group.addTask {
                        for await notice in productKeptRefusals {
                            continuation.yield(notice)
                        }
                    }
                }
                continuation.finish()
            }
            continuation.onTermination = { _ in forwarding.cancel() }
        }
    }

    func footerStream() async throws -> AnyAsyncSequence<(any HashableContentConfiguration)?>? {
        if roomStoreProvider.isReadOnlyRoom(chatId) {
            return nil
        }
        switch chatId {
        case .person:
            return nil
        case let .chatExtension(extId, _):
            let chatBot = chatExtensionRegistry.getChatExtensionBot(for: extId)
                .flatMap { $0 as? ChatExtensionActionProvidable }
            guard let chatBot else { return nil }

            return try await chatBot.contentConfiguration()
        }
    }

    func leaveChat() async throws {
        if roomStoreProvider.isReadOnlyRoom(chatId) {
            throw ChatEngineError.readOnlyChat
        }
        if let ref = rustRoomRef {
            try await leaveChatService.leaveRustRoom(productId: ref.productId, roomId: ref.roomId)
            return
        }

        let chat = try await chatRepository
            .fetchOperation(
                by: { [chatId] in chatId.rawRepresentation },
                options: RepositoryFetchOptions()
            )
            .asyncExecute()
            .mapOrThrow(ChatEngineError.missingChat)

        try await leaveChatService.leaveChat(chat)
    }

    func blockUser() async throws {
        guard case let .person(accountId) = chatId else {
            throw ChatEngineError.missingChat
        }

        try await blockUserService.blockUser(accountId: accountId)
    }

    func unblockUser() async throws {
        guard case let .person(accountId) = chatId else {
            throw ChatEngineError.missingChat
        }

        try await blockUserService.unblockUser(accountId: accountId)
    }

    func acceptChatRequest() async throws {
        try await chatRequestContext.acceptIncomingRequest(for: chatId)
    }

    func declineChatRequest() async throws {
        try await chatRequestContext.declineIncomingRequest(for: chatId)
    }

    func cancelChatRequest() async throws {
        try await chatRequestContext.cancelOutgoingRequest(for: chatId)
    }

    func processAction(_ action: Chat.Action) async {
        guard !roomStoreProvider.isReadOnlyRoom(chatId) else { return }
        let actionContext = ChatExtensionActionContext(
            messageRepository: messageRepository,
            rustRoom: rustRoomRef,
            roomStoreProvider: roomStoreProvider
        )
        let extensions = chatExtensionRegistry.getExtensions(for: chatId)
        for chatExtension in extensions {
            await chatExtension.process(action: action, context: actionContext)
        }
    }
}

private extension ChatEngine {
    func makeProcessingContext(history: [ChatExtension.ProcessingHistory]) -> ChatExtensionProcessingContext {
        ChatExtensionProcessingContext(
            chatId: chatId,
            initialHistory: history,
            messageRepository: messageRepository,
            attachmentsUpdateRepository: attachmentsUpdateRepository,
            processingHistoryRepository: historyRepository,
            logger: logger
        )
    }

    var rustRoomRef: ProductRoomRef? {
        guard
            roomStoreProvider.isRustRoom(chatId),
            let productId = chatId.extensionId,
            let roomId = chatId.roomId
        else {
            return nil
        }
        return ProductRoomRef(productId: productId, roomId: roomId)
    }

    func sendUserMessage(_ content: Chat.LocalMessage.Content, to ref: ProductRoomRef) async throws {
        let store = try roomStoreProvider.store()
        switch content {
        case .text, .reply:
            guard let bot = chatExtensionRegistry.getChatExtensionBot(for: ref.productId) else {
                throw ChatEngineError.missingChat
            }
            let committed = try await store.appendUserMessage(
                productId: ref.productId,
                roomId: ref.roomId,
                messageId: nil,
                content: content,
                replyTo: nil,
                timestamp: nil
            )
            // The store picks one route per message: a room registered for user actions hears of it from the
            // core, so posting it here too would deliver it twice.
            guard committed.hostPostsToProduct else { return }
            // Only the committing send owns delivery. Screens may close or subscribe more than once.
            _ = await bot.process(
                message: committed.message,
                lastProcessingOutcome: .firstEncounter,
                context: makeProcessingContext(history: [])
            )
        case let .reacted(reaction):
            try await store.placeUserReaction(
                productId: ref.productId,
                roomId: ref.roomId,
                messageId: reaction.messageId,
                emoji: reaction.emoji
            )
        case let .reactionRemoved(reaction):
            try await store.removeUserReaction(
                productId: ref.productId,
                roomId: ref.roomId,
                messageId: reaction.messageId,
                emoji: reaction.emoji
            )
        case let .edited(edit):
            guard let text = edit.newContent.text else {
                throw ProductRoomStoreError.unsupportedUserContent
            }
            _ = try await store.editUserMessage(
                productId: ref.productId,
                roomId: ref.roomId,
                messageId: edit.messageId,
                newText: text
            )
        default:
            throw ProductRoomStoreError.unsupportedUserContent
        }
    }

    func sendUserMessageToExistingChat(with content: Chat.LocalMessage.Content) async throws {
        let status = determineInitialMessageStatus(chatId: chatId)
        let newMessage = Chat.LocalMessage
            .newMessage(to: chatId, content: content)
            .replacingStatus(status)

        try await messageRepository.saveOperation({ [newMessage] }, { [] }).asyncExecute()
    }

    func determineInitialMessageStatus(chatId: Chat.Id) -> Chat.LocalMessage.Status {
        switch chatId {
        case .chatExtension:
            .outgoing(.delivered)
        case .person:
            .outgoing(.new)
        }
    }
}

extension NativeChatRefusal {
    /// The product's own reason when it gave one, otherwise what the user did that it refused.
    var notice: String {
        reason ?? action.notice
    }
}
