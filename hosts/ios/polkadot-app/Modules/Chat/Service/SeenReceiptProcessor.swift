import CoreData
import Foundation
import SubstrateSdk

final class SeenReceiptProcessor {
    private let storageFacade: StorageFacadeProtocol
    private let logger: LoggerProtocol

    init(
        storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.storageFacade = storageFacade
        self.logger = logger
    }
}

// MARK: - IncomingMessageProcessing

extension SeenReceiptProcessor: IncomingMessageProcessing {
    func process(messages: [Chat.RemoteMessage], from contact: Chat.Contact) {
        let seenContents = extractSeenReceipts(from: messages)

        guard !seenContents.isEmpty else {
            return
        }

        Task { [weak self] in
            do {
                try await self?.apply(seenContents, from: contact.accountId)
            } catch {
                self?.logger.warning("Failed to apply seen receipt: \(error)")
            }
        }
    }
}

// MARK: - Receive

extension SeenReceiptProcessor {
    func extractSeenReceipts(from messages: [Chat.RemoteMessage]) -> [ChatRemoteMessageContent.SeenContent] {
        messages.compactMap { message in
            guard case let .seen(seenContent) = message.versioned.ensureV1()?.content else {
                return nil
            }

            return seenContent
        }
    }
}

// MARK: - Apply

extension SeenReceiptProcessor {
    func apply(_ contents: [ChatRemoteMessageContent.SeenContent], from accountId: AccountId) async throws {
        let chatId = Chat.Id.person(accountId)

        try await storageFacade.databaseService.performWrite { context in
            guard let chat: CDChat = try context.first(for: .chat(for: chatId.rawRepresentation)) else {
                return
            }

            guard let resolvedOrder = try context.seenReceiptOrder(for: contents, in: chatId),
                  resolvedOrder > chat.peerSeenOrder else {
                return
            }

            chat.peerSeenOrder = resolvedOrder
            chat.contact?.modifiedAt = Date()
        }
    }
}
