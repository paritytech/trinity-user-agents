import Foundation
import MessageExchangeKit
import Operation_iOS
import Testing
import os

@testable import polkadot_app

@Suite("Compacted message expansion", .timeLimit(.minutes(1)))
struct CompactedMessageExpansionServiceTests {
    enum UnavailableContact {
        case blocked
        case missing
    }

    private let fixture = SeenReceiptStorageFixture()
    private let inbox = RecordingChatInboxService()

    @Test func expandedBatchEntersInboxInPlaceOfContainer() async throws {
        try await fixture.seedChat()
        let expanded = [textMessage("expanded"), seenReceipt(for: "sent")]

        await makeService(claimer: StubChatMessageClaimer(batch: expanded)).expand(message: container)

        let batch = try #require(inbox.handledBatches.first)
        #expect(batch.messages.map(\.messageId) == expanded.map(\.messageId))
        #expect(batch.contact.accountId == fixture.peerAccountId)
        #expect(placedMessageId(batch.placement) == container.messageId)
    }

    @Test(arguments: [UnavailableContact.blocked, .missing])
    func unavailableContactIsNeverClaimed(state: UnavailableContact) async throws {
        if case .blocked = state {
            try await fixture.seedChat(isBlocked: true)
        }
        let claimer = StubChatMessageClaimer(batch: [textMessage("expanded")])

        await makeService(claimer: claimer).expand(message: container)

        #expect(claimer.claimedMessageIds.isEmpty)
        #expect(inbox.handledBatches.isEmpty)
    }

    @Test func failedExpansionStartsNextPending() async throws {
        let context = CompactedMessageExpansionContext(maxConcurrentExpansions: 1, logger: Logger.shared)
        let (neverFinishes, keepAlive) = AsyncStream<Void>.makeStream()
        let started = OSAllocatedUnfairLock<[Chat.MessageId]>(initialState: [])

        await context.processExpansion(messageId: "first") {
            Task { for await _ in neverFinishes {} }
        }
        await context.processExpansion(messageId: "second") {
            started.withLock { $0.append("second") }
            return Task {}
        }
        #expect(started.withLock { $0 }.isEmpty)

        await context.handleFailed(messageId: "first")

        #expect(started.withLock { $0 } == ["second"])
        keepAlive.finish()
    }
}

private extension CompactedMessageExpansionServiceTests {
    var container: Chat.LocalMessage {
        fixture.makeMessage(
            id: "container",
            status: .incoming(.new),
            timestamp: 2_000,
            content: .compactedMessages(
                ChatRemoteMessageContent.CompactedMessagesContent(
                    claimIdentifier: Data(repeating: 0x01, count: 32),
                    claimTicket: Data(repeating: 0x02, count: 32),
                    node: .wssUrl("wss://localhost:8000")
                )
            )
        )
    }

    func makeService(claimer: ChatMessageClaiming) -> CompactedMessageExpansionService {
        CompactedMessageExpansionService(
            claimer: claimer,
            messageProviderFactory: MockChatMessageDataProviderFactory(),
            inboxService: inbox,
            contactsStorageService: ContactsLocalStorageService(storageFacade: fixture.facade),
            context: CompactedMessageExpansionContext(logger: Logger.shared),
            logger: Logger.shared
        )
    }

    func placedMessageId(_ placement: IncomingMessagePlacement) -> Chat.MessageId? {
        guard case let .inPlaceOf(compacted) = placement else {
            return nil
        }

        return compacted.messageId
    }

    func textMessage(_ id: Chat.MessageId) -> Chat.RemoteMessage {
        Chat.RemoteMessage(messageId: id, timestamp: 2_500, versioned: .v1(.init(content: .text(id))))
    }

    func seenReceipt(for messageId: Chat.MessageId) -> Chat.RemoteMessage {
        Chat.RemoteMessage.newMessage(with: .seen(.init(messageId: messageId, timestamp: 1_000)))
    }
}
