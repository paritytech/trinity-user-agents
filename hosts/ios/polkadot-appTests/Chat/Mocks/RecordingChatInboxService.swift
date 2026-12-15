import Foundation
import MessageExchangeKit
import os

@testable import polkadot_app

final class RecordingChatInboxService: ChatInboxServicing {
    struct HandledBatch {
        let messages: [Chat.RemoteMessage]
        let contact: Chat.Contact
        let placement: IncomingMessagePlacement
    }

    private let batches = OSAllocatedUnfairLock<[HandledBatch]>(initialState: [])

    var handledBatches: [HandledBatch] {
        batches.withLock { $0 }
    }

    func handleIncomingMessages(
        messages: [Chat.RemoteMessage],
        from contact: Chat.Contact,
        placement: IncomingMessagePlacement,
        completion: @escaping (MessageExchange.ResponseCode) -> Void
    ) {
        batches.withLock {
            $0.append(HandledBatch(messages: messages, contact: contact, placement: placement))
        }

        completion(.success)
    }

    func setupCallCoordinator(_: CallCoordinating) {}
}
