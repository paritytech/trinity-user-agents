import Foundation
import Operation_iOS
import MessageExchangeKit

protocol ChatInboxServicing: AnyObject {
    func handleIncomingMessages(
        messages: [Chat.RemoteMessage],
        from contact: Chat.Contact,
        placement: IncomingMessagePlacement,
        completion: @escaping (MessageExchange.ResponseCode) -> Void
    )

    func setupCallCoordinator(_ callCoordinator: CallCoordinating)
}

enum ChatInboxError: Error {
    case rejected(MessageExchange.ResponseCode)
}

extension ChatInboxServicing {
    func handleIncomingMessages(
        _ messages: [Chat.RemoteMessage],
        from contact: Chat.Contact,
        placement: IncomingMessagePlacement
    ) async throws {
        let code = await withCheckedContinuation { continuation in
            handleIncomingMessages(messages: messages, from: contact, placement: placement) { code in
                continuation.resume(returning: code)
            }
        }

        guard case .success = code else {
            throw ChatInboxError.rejected(code)
        }
    }
}

final class ChatInboxService {
    let messagesStorageService: MessagesLocalStorageServicing
    let workQueue: DispatchQueue
    let operationQueue: OperationQueue
    let incomingMessageProcessor: IncomingMessageProcessing
    let logger: LoggerProtocol

    weak var callCoordinator: CallCoordinating?

    init(
        incomingMessageProcessor: IncomingMessageProcessing,
        messagesStorageService: MessagesLocalStorageServicing,
        workQueue: DispatchQueue,
        operationQueue: OperationQueue,
        logger: LoggerProtocol
    ) {
        self.incomingMessageProcessor = incomingMessageProcessor
        self.messagesStorageService = messagesStorageService
        self.workQueue = workQueue
        self.operationQueue = operationQueue
        self.logger = logger
    }
}

extension ChatInboxService: ChatInboxServicing {
    func setupCallCoordinator(_ callCoordinator: CallCoordinating) {
        self.callCoordinator = callCoordinator
    }

    func handleIncomingMessages(
        messages: [Chat.RemoteMessage],
        from contact: Chat.Contact,
        placement: IncomingMessagePlacement,
        completion: @escaping (MessageExchange.ResponseCode) -> Void
    ) {
        workQueue.async { [weak self] in
            guard let self else {
                return
            }

            let freshMessages = messages.filter { !contact.isStale(leftChat: $0) }

            if freshMessages.count < messages.count {
                logger.debug("Dropped \(messages.count - freshMessages.count) stale leftChat message(s)")
            }

            let callMessages = freshMessages.filter(\.isForCallProtocol)

            if !callMessages.isEmpty {
                Task { [weak self] in
                    await self?.handleCallMessages(callMessages, from: contact)
                }
            }

            if freshMessages.contains(where: \.isLeftChat) {
                Task { [weak self] in
                    await self?.callCoordinator?.endCall(withPeer: contact.accountId)
                }
            }

            let localMessages: [Chat.LocalMessage] = freshMessages.compactMap { message in
                guard Chat.LocalMessage.supportsRemote(message) else {
                    return nil
                }

                return Chat.LocalMessage(
                    remote: message,
                    creationSource: .localDevice,
                    status: .incoming(.new),
                    contactId: contact.accountId
                )
            }

            handleLocalMessages(localMessages, placement: placement, completion: completion)

            incomingMessageProcessor.process(messages: freshMessages, from: contact)
        }
    }
}

private extension ChatInboxService {
    func handleCallMessages(_ messages: [Chat.RemoteMessage], from contact: Chat.Contact) async {
        guard let callCoordinator else {
            logger.error("Call coordinator not set")
            return
        }

        let peer = CallPeer(name: contact.username, accountId: contact.accountId)
        for message in messages {
            await callCoordinator.handleIncomingCall(in: message, from: peer)
        }
    }

    func handleLocalMessages(
        _ messages: [Chat.LocalMessage],
        placement: IncomingMessagePlacement,
        completion: @escaping (MessageExchange.ResponseCode) -> Void
    ) {
        let operation: BaseOperation<Void>

        switch placement {
        case .latest:
            guard !messages.isEmpty else {
                completion(.success)
                return
            }

            operation = messagesStorageService.insertOrUpdate(messages)
        case let .inPlaceOf(compacted):
            // An empty batch still has to flag its container as expanded.
            operation = messagesStorageService.insertExpanded(from: compacted, messages: messages)
        }

        execute(
            operation: operation,
            inOperationQueue: operationQueue,
            runningCallbackIn: workQueue
        ) { [logger] result in
            switch result {
            case .success:
                logger.info("Incoming \(messages.count) messages processed successfully")
                completion(.success)
            case let .failure(error):
                logger.warning("Failed to process incoming messages: \(error)")
                completion(.invalidMessage)
            }
        }
    }
}

extension MessageExchange.ResponseCode {
    static var invalidMessage: Self {
        .failure(100)
    }
}
