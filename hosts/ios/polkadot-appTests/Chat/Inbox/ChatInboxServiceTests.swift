import Foundation
import MessageExchangeKit
import Operation_iOS
import Testing

@testable import polkadot_app

@Suite("Chat inbox placement", .timeLimit(.minutes(1)))
struct ChatInboxServiceTests {
    private let fixture = SeenReceiptStorageFixture()
    private let callCoordinator = SpyCallCoordinator()

    @Test func expandedBatchTakesContainerPlaceAndReachesProcessors() async throws {
        try await seedChatWithContainer()

        try await makeInbox().handleIncomingMessages(
            [textMessage("expanded", timestamp: 2_500), seenReceipt(for: "sent")],
            from: fixture.makePeer(),
            placement: .inPlaceOf(compacted: container)
        )

        #expect(try await row("expanded")?.order == 10)
        #expect(try await row("container")?.contentExpanded == true)
        try await waitForPeerSeenOrder(4)
    }

    @Test func seenOnlyBatchStillMarksContainerExpanded() async throws {
        try await seedChatWithContainer()
        let rowsBefore = try await fixture.messageCount()

        try await makeInbox().handleIncomingMessages(
            [seenReceipt(for: "sent")],
            from: fixture.makePeer(),
            placement: .inPlaceOf(compacted: container)
        )

        #expect(try await row("container")?.contentExpanded == true)
        #expect(try await fixture.messageCount() == rowsBefore)
    }

    @Test func rejectedBatchThrowsAndPersistsNothing() async throws {
        try await fixture.seedChat()
        let unsavedContainer = container

        await #expect(throws: ChatInboxError.self) {
            try await makeInbox().handleIncomingMessages(
                [textMessage("expanded", timestamp: 2_500)],
                from: fixture.makePeer(),
                placement: .inPlaceOf(compacted: unsavedContainer)
            )
        }

        #expect(try await row("expanded") == nil)
    }

    @Test func callMessageInExpandedBatchReachesCallCoordinator() async throws {
        try await seedChatWithContainer()
        let offer = Chat.RemoteMessage(
            messageId: "offer",
            timestamp: 2_500,
            versioned: .v1(.init(content: .dataChannelOffer(.init(sdp: Data(), purpose: .audio))))
        )

        try await makeInbox().handleIncomingMessages(
            [offer],
            from: fixture.makePeer(),
            placement: .inPlaceOf(compacted: container)
        )

        #expect(await callCoordinator.nextIncomingCall()?.messageId == "offer")
    }

    @Test func leftChatMarksContactLeftAndEndsCallWithPeer() async throws {
        try await fixture.seedChat()

        try await makeInbox().handleIncomingMessages(
            [leftChatMessage(timestamp: 2_000)],
            from: fixture.makePeer(),
            placement: .latest
        )

        #expect(try await fetchStoredContact().isPeerLeft)
        #expect(await callCoordinator.nextEndedPeer() == fixture.peerAccountId)
    }

    @Test func leftChatSentBeforeRejoinIsIgnored() async throws {
        let peer = try await seedAcceptedChat(acceptedAt: Date(timeIntervalSince1970: 300))

        try await makeInbox().handleIncomingMessages(
            [leftChatMessage(timestamp: 200_000)],
            from: peer,
            placement: .latest
        )

        #expect(try await row("left") == nil)
        #expect(try await fetchStoredContact().peerLeftAt == nil)
    }
}

private extension ChatInboxServiceTests {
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

    func seedChatWithContainer() async throws {
        try await fixture.seedChat()
        try await fixture.insertMessage(
            fixture.makeMessage(id: "sent", status: .outgoing(.sent), timestamp: 1_000),
            order: 4
        )
        try await fixture.insertMessage(container, order: 10)
        try await fixture.insertMessage(
            fixture.makeMessage(id: "after", status: .outgoing(.sent), timestamp: 3_000),
            order: 12
        )
    }

    func makeInbox() -> ChatInboxService {
        let messagesStorageService = MessagesLocalStorageService(
            repositoryFactory: ChatMessageRepositoryFactory(
                storageFacade: fixture.facade,
                orderAllocator: InMemoryChatMessageOrderAllocator()
            ),
            statusUpdateRepositoryFactory: ChatMessageStatusUpdateRepositoryFactory(storageFacade: fixture.facade),
            storageFacade: fixture.facade,
            operationQueue: OperationQueue(),
            logger: Logger.shared
        )

        let inbox = ChatInboxService(
            incomingMessageProcessor: SeenReceiptProcessor(storageFacade: fixture.facade),
            messagesStorageService: messagesStorageService,
            workQueue: DispatchQueue(label: "io.polkadot.tests.inbox"),
            operationQueue: OperationQueue(),
            logger: Logger.shared
        )

        inbox.setupCallCoordinator(callCoordinator)

        return inbox
    }

    func leftChatMessage(timestamp: Chat.Timestamp) -> Chat.RemoteMessage {
        Chat.RemoteMessage(messageId: "left", timestamp: timestamp, versioned: .v1(.init(content: .leftChat)))
    }

    func seedAcceptedChat(acceptedAt: Date) async throws -> Chat.Contact {
        var peer = fixture.makePeer()
        peer.acceptedAt = acceptedAt

        try await fixture.facade.makeRepo(mapper: ChatContactMapper())
            .saveOperation({ [peer] }, { [] })
            .asyncExecute()

        try await fixture.facade.makeRepo(mapper: ChatModelMapper())
            .saveOperation({ [.newChatWithContact(peer)] }, { [] })
            .asyncExecute()

        return peer
    }

    func fetchStoredContact() async throws -> Chat.Contact {
        let peerId = fixture.peerAccountId
        let contact = try await fixture.facade.makeRepo(mapper: ChatContactMapper())
            .fetchOperation(by: { peerId.toHex() }, options: .init())
            .asyncExecute()

        return try #require(contact)
    }

    func textMessage(_ id: Chat.MessageId, timestamp: Chat.Timestamp) -> Chat.RemoteMessage {
        Chat.RemoteMessage(messageId: id, timestamp: timestamp, versioned: .v1(.init(content: .text(id))))
    }

    func seenReceipt(for messageId: Chat.MessageId) -> Chat.RemoteMessage {
        Chat.RemoteMessage.newMessage(with: .seen(.init(messageId: messageId, timestamp: 1_000)))
    }

    func row(_ id: Chat.MessageId) async throws -> (order: Int64, contentExpanded: Bool)? {
        try await fixture.facade.databaseService.performRead { context in
            let entity: CDChatMessage? = try context.first(for: .chatMessage(with: id))
            return entity.map { ($0.order, $0.contentExpanded) }
        }
    }

    func waitForPeerSeenOrder(_ expected: UInt64) async throws {
        let chats = fixture.facade.subscribeSingle(
            mapper: AnyCoreDataMapper(ChatModelMapper()),
            filter: .chat(for: fixture.chatId.rawRepresentation)
        )

        for try await chat in chats where chat?.peerSeenOrder == expected {
            return
        }
    }
}
