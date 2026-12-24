import Foundation
import StructuredConcurrency

protocol CompactedMessageExpansionServicing {
    func start()
    func stop()
}

final class CompactedMessageExpansionService {
    private let claimer: ChatMessageClaiming
    private let messageProviderFactory: ChatMessageDataProviderMaking
    private let inboxService: ChatInboxServicing
    private let contactsStorageService: ContactsLocalStorageServicing
    private let context: CompactedMessageExpansionContext
    private let logger: LoggerProtocol

    private var monitoringTask: Task<Void, Never>?

    init(
        claimer: ChatMessageClaiming,
        messageProviderFactory: ChatMessageDataProviderMaking,
        inboxService: ChatInboxServicing,
        contactsStorageService: ContactsLocalStorageServicing,
        context: CompactedMessageExpansionContext,
        logger: LoggerProtocol
    ) {
        self.claimer = claimer
        self.messageProviderFactory = messageProviderFactory
        self.inboxService = inboxService
        self.contactsStorageService = contactsStorageService
        self.context = context
        self.logger = logger
    }
}

// MARK: - CompactedMessageExpansionServicing

extension CompactedMessageExpansionService: CompactedMessageExpansionServicing {
    func start() {
        logger.debug("Starting expansion service")

        monitoringTask?.cancel()

        monitoringTask = Task { [weak self] in
            guard let self else { return }

            do {
                let stream = messageProviderFactory.subscribeMessages(
                    with: .incomingCompactedMessages()
                )

                for try await messages in stream {
                    logger.debug("Messages to expand: \(messages.count)")

                    for message in messages {
                        await performExpansionIfNeeded(for: message)
                    }
                }
            } catch {
                logger.error("Compacted message monitoring failed: \(error)")
            }
        }
    }

    func stop() {
        logger.debug("Stopping expansion service")

        monitoringTask?.cancel()
        monitoringTask = nil

        Task {
            await context.cancelAll()
        }
    }
}

// MARK: - Expansion

extension CompactedMessageExpansionService {
    enum ExpansionError: Error {
        case notFromContact
        case missingContact
        case blockedContact
    }

    /// The inbox runs inside the claim so the claimer acks only after the batch is persisted.
    func expand(message: Chat.LocalMessage) async {
        let messageId = message.messageId

        logger.debug("Starting expansion for compacted message \(messageId)")

        do {
            let contact = try await resolveContact(for: message)

            try await claimer.claim(message: message) { [inboxService] expandedMessages in
                try await inboxService.handleIncomingMessages(
                    expandedMessages,
                    from: contact,
                    placement: .inPlaceOf(compacted: message)
                )
            }

            await context.handleCompleted(messageId: messageId)

            logger.debug("Expanded compacted message \(messageId)")
        } catch ExpansionError.blockedContact {
            logger.warning("Skipping expansion of \(messageId): contact is blocked")

            await context.handleFailed(messageId: messageId)
        } catch {
            guard !Task.isCancelled else { return }

            logger.error("Failed to expand compacted message \(messageId): \(error)")

            await context.handleFailed(messageId: messageId)
        }
    }
}

private extension CompactedMessageExpansionService {
    func performExpansionIfNeeded(for message: Chat.LocalMessage) async {
        await context.processExpansion(messageId: message.messageId) { [weak self] in
            Task { [weak self] in
                await self?.expand(message: message)
            }
        }
    }

    func resolveContact(for message: Chat.LocalMessage) async throws -> Chat.Contact {
        guard case let .contact(accountId) = message.origin else {
            throw ExpansionError.notFromContact
        }

        guard let contact = try await contactsStorageService.getContact(by: accountId).asyncExecute() else {
            throw ExpansionError.missingContact
        }

        guard !contact.isBlocked else {
            throw ExpansionError.blockedContact
        }

        return contact
    }
}
