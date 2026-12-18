import Foundation
import MessageExchangeKit
import Operation_iOS
import Testing
@testable import polkadot_app

struct LeftChatStateTests {
    struct PeerMetadataScenario: Sendable {
        let isBlocked: Bool
        let peerLeftAt: Date?
        let chatRequest: Chat.Request?
        let expectedInput: Chat.PeerMetadataInput
        let expectedMoreActions: [Chat.PeerAction]
    }

    struct NonLeftMessageScenario: Sendable {
        let status: Chat.LocalMessage.Status
        let content: Chat.LocalMessage.Content
    }

    private let fixture = SeenReceiptStorageFixture()
    private let acceptorDevice = Chat.PeerDevice(
        statementAccountId: Data(repeating: 0x0C, count: 32),
        encryptionPublicKey: Data(repeating: 0x0D, count: 32)
    )

    @Test(arguments: [
        PeerMetadataScenario(
            isBlocked: true,
            peerLeftAt: Date(timeIntervalSince1970: 200),
            chatRequest: nil,
            expectedInput: .blockedUser,
            expectedMoreActions: []
        ),
        PeerMetadataScenario(
            isBlocked: false,
            peerLeftAt: Date(timeIntervalSince1970: 200),
            chatRequest: Chat.Request(
                requestId: "r1",
                contactAccountId: Data(repeating: 0x01, count: 32),
                timestamp: 1,
                status: .incoming(.new),
                message: nil
            ),
            expectedInput: .incomingRequest,
            expectedMoreActions: []
        ),
        PeerMetadataScenario(
            isBlocked: false,
            peerLeftAt: Date(timeIntervalSince1970: 200),
            chatRequest: nil,
            expectedInput: .peerLeft,
            expectedMoreActions: [.blockUser, .leaveChat]
        ),
        PeerMetadataScenario(
            isBlocked: false,
            peerLeftAt: nil,
            chatRequest: nil,
            expectedInput: .inputField(.init(canPay: true, canAttachFile: true)),
            expectedMoreActions: [.audioCall, .videoCall, .blockUser, .leaveChat]
        )
    ])
    func peerMetadataPrecedenceBlockedThenRequestThenLeft(_ scenario: PeerMetadataScenario) {
        let metadata = makeContact(
            isBlocked: scenario.isBlocked,
            peerLeftAt: scenario.peerLeftAt,
            chatRequest: scenario.chatRequest
        ).toPeerMetadata()

        #expect(metadata.input == scenario.expectedInput)
        #expect(metadata.moreActions == scenario.expectedMoreActions)
    }

    @Test(arguments: [
        NonLeftMessageScenario(status: .incoming(.new), content: .text("text")),
        NonLeftMessageScenario(status: .outgoing(.new), content: .leftChat)
    ])
    func messageOtherThanIncomingLeftChatDoesNotMarkPeerLeft(_ scenario: NonLeftMessageScenario) async throws {
        try await seedChat()
        try await fixture.insertMessage(
            fixture.makeMessage(id: "message", status: scenario.status, timestamp: 2, content: scenario.content),
            order: 2
        )

        let contact = try await fetchStoredContact()

        #expect(contact.peerLeftAt == nil)
    }

    @Test func rejoinAcceptClearsPeerLeft() async throws {
        try await seedChat()
        try await insertIncomingLeftChat()

        let remote = makeRemoteRequest()
        let device = acceptorDevice
        try await fixture.facade.databaseService.performWrite { [remote, device] context in
            let request = try context.insertNew(CDChatRequest.self)
            try AcceptIncomingChatRequestMapper().populate(
                entity: request,
                from: .new(remote, acceptorDevice: device),
                using: context
            )
        }

        let contact = try await fetchStoredContact()
        #expect(!contact.isPeerLeft)
    }

    @Test("The peer's leftChat locks the chat; only a local one marks the contact modified", arguments: Self.sources)
    func incomingLeftChatLocks(source: Chat.LocalMessage.CreationSource) async throws {
        try await seedChat()

        try await insert(leftChat(timestamp: 2_000, source: source), order: 2)

        let contact = try await fetchStoredContact()
        #expect(contact.isPeerLeft)
        #expect(contact.peerLeftAt == Date.fromChatTimestamp(2_000))
        #expect(try await (storedModifiedAt() != nil) == (source == .localDevice))
    }

    @Test(
        "A rejoin newer than the departure ends unlocked whatever order the rows arrive in",
        arguments: Self.sources,
        [true, false]
    )
    func rejoinUnlocksWhateverTheOrder(source: Chat.LocalMessage.CreationSource, leftChatFirst: Bool) async throws {
        try await seedChat()
        let departure = leftChat(timestamp: 1_000, source: source)
        let rejoin = acceptance(timestamp: 2_000, source: source)

        try await insert(leftChatFirst ? departure : rejoin, order: 1)
        #expect(try await fetchStoredContact().isPeerLeft == leftChatFirst)
        try await insert(leftChatFirst ? rejoin : departure, order: 2)

        let contact = try await fetchStoredContact()
        #expect(!contact.isPeerLeft)
        #expect(contact.peerLeftAt == Date.fromChatTimestamp(1_000))
        #expect(contact.acceptedAt == Date.fromChatTimestamp(2_000))
    }

    @Test("Our own leftChat says nothing about the peer", arguments: Self.sources)
    func ownLeftChatDoesNotLock(source: Chat.LocalMessage.CreationSource) async throws {
        try await seedChat()

        try await insert(leftChat(timestamp: 2_000, source: source, status: .outgoing(.sent)), order: 2)

        #expect(try await !fetchStoredContact().isPeerLeft)
    }

    @Test("An acceptance row sets acceptedAt, replacing a synthetic value ahead of the clock", arguments: Self.sources)
    func acceptanceRowFixesAcceptedAt(source: Chat.LocalMessage.CreationSource) async throws {
        try await seedChat()
        try await setAcceptedAt(Date().addingTimeInterval(3_600))

        try await insert(acceptance(timestamp: 1_000, source: source), order: 1)
        try await insert(leftChat(timestamp: 2_000, source: source), order: 2)

        let contact = try await fetchStoredContact()
        #expect(contact.acceptedAt == Date.fromChatTimestamp(1_000))
        #expect(contact.isPeerLeft)
    }

    @Test("Saving the same departure again keeps one lock", arguments: Self.sources)
    func resavingKeepsOneLock(source: Chat.LocalMessage.CreationSource) async throws {
        try await seedChat()
        let departure = leftChat(timestamp: 2_000, source: source)
        let repository = fixture.facade.makeRepo(mapper: ChatMessageEntityMapper())

        try await repository.saveOperation({ [departure] }, { [] }).asyncExecute()
        let first = try await fetchStoredContact().peerLeftAt
        try await repository.saveOperation({ [departure] }, { [] }).asyncExecute()

        #expect(try await fetchStoredContact().peerLeftAt == first)
        #expect(try await fetchStoredContact().isPeerLeft)
    }
}

private extension LeftChatStateTests {
    static let sources: [Chat.LocalMessage.CreationSource] = [.localDevice, .deviceSync]

    var contactRepository: AnyDataProviderRepository<Chat.Contact> {
        fixture.facade.makeRepo(mapper: ChatContactMapper())
    }

    func leftChat(
        timestamp: Chat.Timestamp,
        source: Chat.LocalMessage.CreationSource,
        status: Chat.LocalMessage.Status = .incoming(.new)
    ) -> Chat.LocalMessage {
        makeMessage(id: "left-\(timestamp)", status: status, timestamp: timestamp, content: .leftChat, source: source)
    }

    func acceptance(timestamp: Chat.Timestamp, source: Chat.LocalMessage.CreationSource) -> Chat.LocalMessage {
        makeMessage(
            id: "accepted-\(timestamp)",
            status: .incoming(.new),
            timestamp: timestamp,
            content: .multiChatAccepted(.init(requestId: "rejoin", device: acceptorDevice)),
            source: source
        )
    }

    func makeMessage(
        id: Chat.MessageId,
        status: Chat.LocalMessage.Status,
        timestamp: Chat.Timestamp,
        content: Chat.LocalMessage.Content,
        source: Chat.LocalMessage.CreationSource
    ) -> Chat.LocalMessage {
        Chat.LocalMessage(
            messageId: id,
            chatId: fixture.chatId,
            origin: status.isOutgoing ? .user : .contact(fixture.peerAccountId),
            creationSource: source,
            status: status,
            timestamp: timestamp,
            content: content,
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )
    }

    func insert(_ message: Chat.LocalMessage, order: Int64) async throws {
        try await fixture.insertMessage(message, order: order)
    }

    func storedModifiedAt() async throws -> Date? {
        try await fixture.facade.databaseService.performRead { [fixture] context in
            let contact: CDChatContact? = try context.first(for: .contact(for: fixture.peerAccountId))
            return contact?.modifiedAt
        }
    }

    func setAcceptedAt(_ date: Date) async throws {
        try await fixture.facade.databaseService.performWrite { [fixture] context in
            let contact: CDChatContact? = try context.first(for: .contact(for: fixture.peerAccountId))
            contact?.acceptedAt = date
        }
    }

    func makeContact(
        isBlocked: Bool = false,
        peerLeftAt: Date? = nil,
        chatRequest: Chat.Request? = nil
    ) -> Chat.Contact {
        Chat.Contact(
            accountId: fixture.peerAccountId,
            username: "Alice",
            publicKey: Data(repeating: 0x02, count: 32),
            pin: nil,
            pushId: nil,
            pushToken: nil,
            voipPushToken: nil,
            peerPlatform: nil,
            lastOwnToken: nil,
            voipLastOwnToken: nil,
            chatRequest: chatRequest,
            ownKeyId: .init(signKeyId: "sign-key", encryptionKeyId: "encryption-key"),
            imageData: nil,
            isBlocked: isBlocked,
            devices: [],
            pendingDevicesFanOut: false,
            peerLeftAt: peerLeftAt
        )
    }

    func seedChat() async throws {
        var peer = fixture.makePeer()
        peer.acceptedAt = .distantPast

        try await contactRepository
            .saveOperation({ [peer] }, { [] })
            .asyncExecute()

        try await fixture.facade.makeRepo(mapper: ChatModelMapper())
            .saveOperation({ [.newChatWithContact(peer)] }, { [] })
            .asyncExecute()
    }

    func insertIncomingLeftChat() async throws {
        try await fixture.insertMessage(
            fixture.makeMessage(id: "left", status: .incoming(.new), timestamp: 2, content: .leftChat),
            order: 2
        )
    }

    func fetchStoredContact() async throws -> Chat.Contact {
        let peerId = fixture.peerAccountId
        let contact = try await contactRepository
            .fetchOperation(by: { peerId.toHex() }, options: .init())
            .asyncExecute()

        return try #require(contact)
    }

    func makeRemoteRequest() -> ChatRequest.ValidatedRemoteModel {
        ChatRequest.ValidatedRemoteModel(
            message: Chat.RequestMessage(
                messageId: "rejoin",
                timestamp: 2,
                content: .v1(Chat.RequestContentV1(pushToken: nil, welcomeMessage: nil))
            ),
            peerAccountId: fixture.peerAccountId,
            peerStatementAccountId: fixture.peerAccountId
        )
    }
}
