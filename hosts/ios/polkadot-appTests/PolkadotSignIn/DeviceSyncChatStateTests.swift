@testable import polkadot_app
import CoreData
import Foundation
import MessageExchangeKit
import Operation_iOS
import SubstrateSdk
import Testing

/// The old phone's store (`sender`) is collected and applied to the new phone's store (`receiver`), both real
/// in-memory stores.
@Suite(.timeLimit(.minutes(1)))
struct DeviceSyncChatStateTests {
    private let sender = UserDataStorageTestFacade()
    private let receiver = UserDataStorageTestFacade()
    private let peer = Data(repeating: 7, count: 32)
    private let remoteContact: Chat.RemoteContact

    init() throws {
        remoteContact = try Chat.RemoteContact(
            accountId: Data(repeating: 7, count: 32),
            username: "peer",
            chatPublicKey: Chat.PublicKey(rawData: Data(repeating: 1, count: 32)),
            imageData: nil
        )
    }

    @Test("Decided incoming requests keep their rediscovered statements out; an undecided one isn't transferred")
    func decidedIncomingRequestsAreDeduplicated() async throws {
        try await insertIncomingRequest("accepted", status: .incoming(.accepted))
        try await insertIncomingRequest("declined", status: .incoming(.declined))
        try await insertIncomingRequest("undecided", status: .incoming(.new))

        try await transfer(after: nil)

        let store = makeRequestStoreService()
        #expect(try await store.fetchByRequestId("accepted") != nil)
        #expect(try await store.fetchByRequestId("declined") != nil)
        #expect(try await store.fetchByRequestId("undecided") == nil)
    }

    @Test(
        "An accepted request's message reaches the chat with its content and the sender's order, linked to its row"
    )
    func acceptedRequestMessageReachesTheChat() async throws {
        let content = Chat.VersionedRequestContent.v2Welcome("hello", peer: peer)
        try await insertContact(in: sender)
        try await insertChat(in: sender)
        try await insertAcceptedRequest("accepted", content: content, order: 42, in: sender)
        try await insertContact(in: receiver)
        try await insertChat(in: receiver)

        try await transfer(after: nil, orderAllocator: InMemoryChatMessageOrderAllocator())

        let message = try #require(await storedMessage("accepted", in: receiver))
        #expect(message.content == .versionedChatRequest(content))
        #expect(message.order == 42)
        #expect(message.creationSource == .deviceSync)
        #expect(message.status == .incoming(.seen))
        #expect(try await linkedMessageId(ofRequest: "accepted", in: receiver) == "accepted")
    }

    @Test("Device sync places the request message locally instead of taking the sender's order")
    func syncPlacesTheRequestMessageLocally() async throws {
        try await insertContact(in: sender)
        try await insertChat(in: sender)
        try await insertAcceptedRequest("accepted", content: .welcome("hello"), order: 42, in: sender)
        try await insertContact(in: receiver)
        try await insertChat(in: receiver)
        try await insertTextMessage("later", timestamp: 5_000, in: receiver)

        try await transfer(after: nil)

        let message = try #require(await storedMessage("accepted", in: receiver))
        let later = try #require(await storedMessage("later", in: receiver))
        #expect(message.order != 42)
        #expect(message.order < later.order)
    }

    @Test("An accepted outgoing request reaches the new phone with its message and reads back as accepted")
    func acceptedOutgoingRequestMessageReachesTheChat() async throws {
        let content = Chat.VersionedRequestContent.welcome("hi there")
        try await insertContact(in: sender)
        try await insertChat(in: sender)
        try await insertAcceptedOutgoingRequest("outgoing", content: content, order: 7, in: sender)
        try await insertContact(in: receiver)
        try await insertChat(in: receiver)

        try await transfer(after: nil, orderAllocator: InMemoryChatMessageOrderAllocator())

        let message = try #require(await storedMessage("outgoing", in: receiver))
        #expect(message.content == .versionedChatRequest(content))
        #expect(message.status == .outgoing(.delivered))
        #expect(message.order == 7)
        #expect(try await linkedMessageId(ofRequest: "outgoing", in: receiver) == "outgoing")
        let recollected = try await DeviceSyncChatStateCollector(databaseService: receiver.databaseService)
            .collect(after: nil)
        #expect(recollected.outgoingRequestStatus(of: "outgoing") == .accepted)
    }

    @Test("A synced request whose peer has no chat yet keeps only its row")
    func requestWithoutChatStaysBare() async throws {
        try await insertContact(in: sender)
        try await insertChat(in: sender)
        try await insertAcceptedRequest("accepted", content: .welcome("hello"), order: 42, in: sender)

        try await transfer(after: nil)

        #expect(try await makeRequestStoreService().fetchByRequestId("accepted") != nil)
        #expect(try await storedMessage("accepted", in: receiver) == nil)
    }

    @Test("A sibling's accept of our incoming request marks it accepted here without echo, device or extra row")
    func syncedOwnDeviceAcceptMarksIncomingRequestAccepted() async throws {
        let remote = ChatRequest.ValidatedRemoteModel(
            message: Chat.RequestMessage(messageId: "incoming", timestamp: 1_000, content: .welcome("hi")),
            peerAccountId: peer,
            peerStatementAccountId: Data(repeating: 8, count: 32)
        )
        try await makeRequestStoreService().newIncomingRequestFromRemote(
            remote,
            contact: remoteContact,
            ownKeyId: ownKeyId()
        )

        try await applySyncedMessages([acceptanceOfOurs(requestId: "incoming", timestamp: 2_000)])

        let request = try #require(await makeRequestStoreService().fetchByRequestId("incoming"))
        #expect(request.status == .incoming(.accepted))
        let contact = try #require(await ContactsLocalStorageService(storageFacade: receiver, logger: MockLogger())
            .getContact(by: peer).asyncExecute())
        #expect(contact.chatRequest == nil)
        #expect(contact.acceptedAt == Date.fromChatTimestamp(2_000))
        #expect(contact.pendingDevicesFanOut)
        #expect(contact.devices.isEmpty)
        #expect(try await contactModifiedAt() == nil)
        #expect(try await acceptanceRowCount() == 1)
    }

    @Test("A blocked contact stays blocked on the new phone")
    func blockedContactStaysBlocked() async throws {
        try await insertContact(in: sender)
        try await setBlocked(true, in: sender)
        try await insertContact(in: receiver)

        try await transfer(after: nil)

        #expect(try await isBlocked(in: receiver))
    }

    @Test("A pending outgoing request is renewed from the new phone with the same content")
    func pendingOutgoingRequestIsRenewed() async throws {
        let message = Chat.RequestMessage(
            messageId: "outgoing",
            timestamp: 1_000,
            content: .v1(Chat.RequestContentV1(pushToken: nil, welcomeMessage: nil))
        )
        try await insertOutgoingRequest(message, in: sender)

        try await transfer(after: nil)

        let candidates = try await ChatRequestOutgoingStore(storageFacade: receiver).renewalCandidates()
        #expect(candidates.map(\.input.message) == [message])
    }

    @Test("Changes after the checkpoint travel incrementally: an unblock and a decided request")
    func incrementalChangesAfterCheckpoint() async throws {
        try await insertContact(in: sender)
        try await setBlocked(true, in: sender)
        try await insertContact(in: receiver)
        try await transfer(after: nil)
        let checkpoint = Date()

        try await setBlocked(false, in: sender)
        try await insertIncomingRequest("accepted-later", status: .incoming(.accepted))
        try await transfer(after: checkpoint)

        #expect(try await isBlocked(in: receiver) == false)
        #expect(try await makeRequestStoreService().fetchByRequestId("accepted-later") != nil)
    }

    @Test("A status update for a request the new phone doesn't have leaves discovery's lookup working")
    func statusUpdateForUnknownRequestIsIgnored() async throws {
        try await makeApplier().applyIncomingStatusUpdates([
            Chat.DeviceSyncIncomingRequestStatusUpdate(requestId: "unknown", status: .accepted)
        ])

        #expect(try await makeRequestStoreService().fetchByRequestId("unknown") == nil)
    }

    @Test("Applying synced changes doesn't mark them modified, so they aren't sent back")
    func appliedChangesAreNotEchoed() async throws {
        try await insertContact(in: sender)
        try await setBlocked(true, in: sender)
        try await insertContact(in: receiver)
        try await insertIncomingRequest("accepted", status: .incoming(.accepted))
        let checkpoint = Date()

        try await transfer(after: nil)

        let echoed = try await DeviceSyncChatStateCollector(databaseService: receiver.databaseService)
            .collect(after: checkpoint)
        #expect(echoed.isEmpty)
    }

    @Test("Contact devices arrive with their status and peer time; only active ones route, nothing is sent back")
    func contactDevicesTravelWithStatus() async throws {
        let kept = makeDevice(0x21)
        let removed = makeDevice(0x22)
        try await insertContact(in: sender)
        try await insertContact(in: receiver)
        try await updateDevices(
            [
                .changed(kept, status: .active, changedAt: 10),
                .changed(removed, status: .active, changedAt: 11),
                .removed(statementAccountId: removed.statementAccountId, changedAt: 12)
            ],
            in: sender
        )
        let checkpoint = Date()

        try await transfer(after: nil)

        let rows = try await deviceRows(in: receiver)
        #expect(rows[kept.statementAccountId]?.status == .active)
        #expect(rows[kept.statementAccountId]?.changedAt == 10)
        #expect(rows[removed.statementAccountId]?.status == .inactive)
        #expect(rows[removed.statementAccountId]?.changedAt == 12)
        let contact = try await ContactsLocalStorageService(storageFacade: receiver, logger: MockLogger())
            .getContact(by: peer)
            .asyncExecute()
        #expect(contact?.devices == [kept])
        let echoed = try await DeviceSyncChatStateCollector(databaseService: receiver.databaseService)
            .collect(after: checkpoint)
        #expect(echoed.isEmpty)
    }

    @Test("An older synced device change doesn't overwrite the new phone's newer one")
    func olderSyncedDeviceChangeIsIgnored() async throws {
        let device = makeDevice(0x21)
        try await insertContact(in: sender)
        try await insertContact(in: receiver)
        try await updateDevices([.changed(device, status: .active, changedAt: 10)], in: sender)
        try await updateDevices(
            [
                .changed(device, status: .active, changedAt: 15),
                .removed(statementAccountId: device.statementAccountId, changedAt: 20)
            ],
            in: receiver
        )

        try await transfer(after: nil)

        let row = try await deviceRows(in: receiver)[device.statementAccountId]
        #expect(row?.status == .inactive)
        #expect(row?.changedAt == 20)
    }

    @Test("The peer's seen mark lands on the new phone at that phone's own order", arguments: [false, true])
    func peerSeenMarkReachesTheNewPhone(inheritsOrder: Bool) async throws {
        try await insertContactAndChat(in: sender)
        try await insertContactAndChat(in: receiver)
        let first = try await insertTextMessage("a", timestamp: 1_000, status: .outgoing(.sent), in: sender)
        let seen = try await insertTextMessage("b", timestamp: 2_000, status: .outgoing(.sent), in: sender)
        try await markPeerSeen(seen, in: sender)
        let allocator = inheritsOrder ? InMemoryChatMessageOrderAllocator() : nil
        try await applySyncedMessages(wire([first, seen]), orderAllocator: allocator)

        try await transfer(after: nil, orderAllocator: allocator)

        let receiverOrder = try #require(await storedMessage("b", in: receiver)).order
        #expect(receiverOrder > 0)
        if inheritsOrder {
            #expect(receiverOrder == seen.order)
        }
        #expect(try await seenState(in: receiver).peerSeenOrder == Int64(receiverOrder))
    }

    @Test("Our sent-receipt mark lands on the new phone, so it won't acknowledge those messages again")
    func sentSeenMarkReachesTheNewPhone() async throws {
        try await insertContactAndChat(in: sender)
        try await insertContactAndChat(in: receiver)
        let first = try await insertTextMessage("in1", timestamp: 1_000, in: sender)
        let acknowledged = try await insertTextMessage("in2", timestamp: 2_000, in: sender)
        try await recordSentSeen(acknowledged, in: sender)
        try await applySyncedMessages(wire([first, acknowledged]))

        try await transfer(after: nil)

        let receiverOrder = try #require(await storedMessage("in2", in: receiver)).order
        let state = try await seenState(in: receiver)
        #expect(state.lastSentSeenOrder == Int64(receiverOrder))
        #expect(state.lastSentSeenTimestamp == 2_000)
    }

    @Test("A mark for a message the new phone lacks falls back to the newest posted message before it")
    func missingMessageFallsBackByTimestamp() async throws {
        try await insertContactAndChat(in: sender)
        try await insertContactAndChat(in: receiver)
        let first = try await insertTextMessage("a", timestamp: 1_000, status: .outgoing(.sent), in: sender)
        let second = try await insertTextMessage("b", timestamp: 2_000, status: .outgoing(.sent), in: sender)
        let missing = try await insertTextMessage("c", timestamp: 3_000, status: .outgoing(.sent), in: sender)
        try await markPeerSeen(missing, in: sender)
        try await applySyncedMessages(wire([first, second]))

        try await transfer(after: nil)

        let receiverOrder = try #require(await storedMessage("b", in: receiver)).order
        #expect(try await seenState(in: receiver).peerSeenOrder == Int64(receiverOrder))
    }

    @Test("Applied seen state isn't sent back and an older mark never moves it backwards")
    func seenStateIsNotEchoedAndMovesOnlyForward() async throws {
        try await insertContactAndChat(in: sender)
        try await insertContactAndChat(in: receiver)
        let first = try await insertTextMessage("a", timestamp: 1_000, status: .outgoing(.sent), in: sender)
        let seen = try await insertTextMessage("b", timestamp: 2_000, status: .outgoing(.sent), in: sender)
        try await markPeerSeen(seen, in: sender)
        try await applySyncedMessages(wire([first, seen]))
        let checkpoint = Date()
        try await transfer(after: nil)
        let transferred = try await seenState(in: receiver).peerSeenOrder

        let echoed = try await DeviceSyncChatStateCollector(databaseService: receiver.databaseService)
            .collectSeenStates(after: checkpoint)
        try await makeApplier().applySeenStates([Chat.DeviceSyncChatSeenState(
            chatId: .contact(accountId: peer),
            peerSeen: Chat.DeviceSyncSeenMark(messageId: "a", timestamp: 1_000),
            sentSeen: nil
        )])

        #expect(echoed.isEmpty)
        #expect(try await seenState(in: receiver).peerSeenOrder == transferred)
    }

    @Test("A live receipt after the checkpoint makes the chat's seen state travel incrementally")
    func seenStateTravelsIncrementally() async throws {
        try await insertContactAndChat(in: sender)
        let seen = try await insertTextMessage("a", timestamp: 1_000, status: .outgoing(.sent), in: sender)
        let collector = DeviceSyncChatStateCollector(databaseService: sender.databaseService)
        let checkpoint = Date()

        #expect(try await collector.collectSeenStates(after: checkpoint).isEmpty)
        try await markPeerSeen(seen, in: sender)

        let collected = try await collector.collectSeenStates(after: checkpoint)
        #expect(collected == [.chatsSeenStateUpdated([Chat.DeviceSyncChatSeenState(
            chatId: .contact(accountId: peer),
            peerSeen: Chat.DeviceSyncSeenMark(messageId: "a", timestamp: 1_000),
            sentSeen: nil
        )])])
    }

    @Test("A peer's acceptance applied from sync accepts the request and isn't sent back")
    func syncedAcceptanceIsNotEchoed() async throws {
        let message = Chat.RequestMessage(
            messageId: "outgoing",
            timestamp: 1_000,
            content: .v1(Chat.RequestContentV1(pushToken: nil, welcomeMessage: nil))
        )
        let device = Chat.PeerDevice(
            statementAccountId: Data(repeating: 0x21, count: 32),
            encryptionPublicKey: Data(repeating: 0x22, count: 32)
        )
        try await insertOutgoingRequest(message, in: receiver)
        let checkpoint = Date()
        let contacts = ContactsLocalStorageService(storageFacade: receiver, logger: MockLogger())

        try await DeviceSyncChatAcceptedApplier(
            storageFacade: receiver,
            contactsStorageService: contacts,
            peerLogger: MockLogger()
        ).apply([makePeerAcceptance(requestId: message.messageId, device: device)])

        let echoed = try await DeviceSyncChatStateCollector(databaseService: receiver.databaseService)
            .collect(after: checkpoint)
        #expect(echoed.isEmpty)
        #expect(try await contacts.getContact(by: peer).asyncExecute()?.chatRequest == nil)
    }
}

private extension DeviceSyncChatStateTests {
    struct DeviceRow {
        let status: Chat.ContactDeviceStatus?
        let changedAt: Int64
    }

    func makeDevice(_ byte: UInt8) -> Chat.PeerDevice {
        Chat.PeerDevice(
            statementAccountId: Data(repeating: byte, count: 32),
            encryptionPublicKey: Data(repeating: byte + 0x10, count: 32)
        )
    }

    func updateDevices(_ changes: [Chat.DeviceChange], in facade: UserDataStorageTestFacade) async throws {
        try await ContactsLocalStorageService(storageFacade: facade, logger: MockLogger())
            .updateDeviceSettings([Chat.ContactDeviceSettings(accountId: peer, changes: changes)])
            .asyncExecute()
    }

    func deviceRows(in facade: UserDataStorageTestFacade) async throws -> [Data: DeviceRow] {
        try await facade.databaseService.performRead { context in
            try context.fetch(CDContactDevice.fetchRequest()).reduce(into: [:]) { result, row in
                guard let statementAccountId = row.statementAccountId else { return }
                result[statementAccountId] = DeviceRow(
                    status: Chat.ContactDeviceStatus(rawValue: row.status),
                    changedAt: row.changedAt
                )
            }
        }
    }

    func makePeerAcceptance(requestId: String, device: Chat.PeerDevice) -> Chat.DeviceSyncWireMessage {
        Chat.DeviceSyncWireMessage(
            remote: Chat.RemoteMessage(
                messageId: "acceptance",
                timestamp: 2_000,
                versioned: .v1(Chat.RemoteMessageContentV1(
                    content: .multiChatAccepted(.init(requestId: requestId, device: device))
                ))
            ),
            peerId: peer,
            status: .incoming(.seen),
            order: 1
        )
    }

    func transfer(after cutoff: Date?, orderAllocator: (any ChatMessageOrderAllocating)? = nil) async throws {
        let collector = DeviceSyncChatStateCollector(databaseService: sender.databaseService)
        let entities = try await collector.collect(after: cutoff) + collector.collectSeenStates(after: cutoff)
        let applier = makeApplier(orderAllocator: orderAllocator)

        for sentEntity in entities {
            let entity = try Chat.DeviceSyncEntity(scaleDecoder: ScaleDecoder(data: sentEntity.scaleEncoded()))

            switch entity {
            case let .chatsBlocked(states): try await applier.applyBlockStates(states)
            case let .incomingRequestsAdded(requests): try await applier.applyIncomingRequests(requests)
            case let .incomingRequestsStatusUpdated(updates): try await applier.applyIncomingStatusUpdates(updates)
            case let .outgoingRequestsAdded(requests): try await applier.applyOutgoingRequests(requests)
            case let .outgoingRequestsStatusUpdated(updates): try await applier.applyOutgoingStatusUpdates(updates)
            case let .contactDevicesChanged(changes): try await applier.applyContactDeviceChanges(changes)
            case let .chatsSeenStateUpdated(states): try await applier.applySeenStates(states)
            default: Issue.record("Unexpected entity \(entity.logLabel)")
            }
        }
    }

    func applySyncedMessages(
        _ messages: [Chat.DeviceSyncWireMessage],
        orderAllocator: (any ChatMessageOrderAllocating)? = nil
    ) async throws {
        let messageRepositoryFactory: ChatMessageRepositoryMaking = orderAllocator.map {
            SenderOrderChatMessageRepositoryFactory(storageFacade: receiver, orderAllocator: $0)
        } ?? ChatMessageRepositoryFactory(storageFacade: receiver)
        let applier = DeviceSyncIncomingUpdateApplier(
            remoteContactResolver: MockRemoteContactResolver(result: .success(remoteContact)),
            noContactStrategy: DeviceSyncRetryOnceNoContactStrategy(),
            contactRepositoryFactory: ChatContactRepositoryFactory(storageFacade: receiver),
            chatRepositoryFactory: ChatRepositoryFactory(storageFacade: receiver),
            messageRepositoryFactory: messageRepositoryFactory,
            removedChatRepositoryFactory: RemovedChatRepositoryFactory(storageFacade: receiver),
            chatStateApplier: makeApplier(orderAllocator: orderAllocator),
            coinageStateApplier: EmptyCoinageStateApplier(),
            flow: MockDevicePeerConnectionFlow(startResult: .success(())),
            contactsStorageService: ContactsLocalStorageService(storageFacade: receiver, logger: MockLogger()),
            notificationsCleaner: StubPushNotificationsCleaner(),
            storageFacade: receiver,
            peerLogger: MockLogger()
        )
        try await applier.apply(Chat.DeviceSyncUpdate(id: 1, entities: [.messages(messages)], timePoint: 0))
    }

    /// Our own acceptance as a sibling stored it: an outgoing `multiChatAccepted` for the request we received.
    func acceptanceOfOurs(requestId: String, timestamp: Chat.Timestamp) -> Chat.DeviceSyncWireMessage {
        let device = Chat.PeerDevice(
            statementAccountId: Data(repeating: 0x0C, count: 32),
            encryptionPublicKey: Data(repeating: 0x0D, count: 32)
        )
        return Chat.DeviceSyncWireMessage(
            remote: Chat.RemoteMessage(
                messageId: "accepted-\(requestId)",
                timestamp: timestamp,
                versioned: .v1(.init(content: .multiChatAccepted(.init(requestId: requestId, device: device))))
            ),
            peerId: peer,
            status: .outgoing(.sent),
            order: 1
        )
    }

    func contactModifiedAt() async throws -> Date? {
        try await receiver.databaseService.performRead { [peer] context in
            let contact: CDChatContact? = try context.first(for: .contact(for: peer))
            return contact?.modifiedAt
        }
    }

    func acceptanceRowCount() async throws -> Int {
        try await receiver.databaseService.performRead { context in
            let request: NSFetchRequest<CDChatMessage> = CDChatMessage.fetchRequest()
            request.predicate = NSPredicate(
                format: "%K == %d",
                #keyPath(CDChatMessage.contentType),
                Chat.LocalMessage.Content.ContentType.multiChatAccepted.rawValue
            )
            return try context.count(for: request)
        }
    }

    func makeApplier(orderAllocator: (any ChatMessageOrderAllocating)? = nil) -> DeviceSyncChatStateApplier {
        DeviceSyncChatStateApplier(
            databaseService: receiver.databaseService,
            remoteContactResolver: MockRemoteContactResolver(result: .success(remoteContact)),
            tldProvider: StubDotNsTldProvider(tld: "dot"),
            orderAllocator: orderAllocator,
            logger: MockLogger()
        )
    }

    func ownKeyId() -> Chat.Contact.Own {
        Chat.Contact.Own(signKeyId: "//wallet//main", encryptionKeyId: "main")
    }

    func insertChat(in facade: UserDataStorageTestFacade) async throws {
        let contact = Chat.Contact(remoteContact: remoteContact, ownKeyId: ownKeyId())
        try await ChatRepositoryFactory(storageFacade: facade)
            .createRepository(forFilter: nil)
            .saveOperation({ [Chat.LocalModel.newChatWithContact(contact)] }, { [] })
            .asyncExecute()
    }

    func insertAcceptedRequest(
        _ requestId: String,
        content: Chat.VersionedRequestContent,
        order: Int64,
        in facade: UserDataStorageTestFacade
    ) async throws {
        try await facade.databaseService.performWrite { [peer] context in
            try context.insertAcceptedIncomingRequest(requestId, content: content, peer: peer, order: order)
        }
    }

    func insertAcceptedOutgoingRequest(
        _ requestId: String,
        content: Chat.VersionedRequestContent,
        order: Int64,
        in facade: UserDataStorageTestFacade
    ) async throws {
        try await facade.databaseService.performWrite { [peer] context in
            try context.insertAcceptedOutgoingRequest(requestId, content: content, peer: peer, order: order)
        }
    }

    @discardableResult
    func insertTextMessage(
        _ messageId: String,
        timestamp: UInt64,
        status: Chat.LocalMessage.Status = .incoming(.seen),
        in facade: UserDataStorageTestFacade
    ) async throws -> Chat.LocalMessage {
        let message = Chat.LocalMessage(
            messageId: messageId,
            chatId: .person(peer),
            origin: status.isOutgoing ? .user : .contact(peer),
            creationSource: .localDevice,
            status: status,
            timestamp: timestamp,
            content: .text(messageId),
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )
        let mapper = ChatMessageEntityMapper(orderAllocator: InMemoryChatMessageOrderAllocator())
        try await facade.createRepository(mapper: AnyCoreDataMapper(mapper))
            .saveOperation({ [message] }, { [] })
            .asyncExecute()

        return try #require(await storedMessage(messageId, in: facade))
    }

    func insertContactAndChat(in facade: UserDataStorageTestFacade) async throws {
        try await insertContact(in: facade)
        try await insertChat(in: facade)
    }

    func wire(_ messages: [Chat.LocalMessage]) throws -> [Chat.DeviceSyncWireMessage] {
        try messages.map { try #require(Chat.DeviceSyncWireMessage(from: $0)) }
    }

    func markPeerSeen(_ message: Chat.LocalMessage, in facade: UserDataStorageTestFacade) async throws {
        try await SeenReceiptProcessor(storageFacade: facade, logger: MockLogger()).apply(
            [ChatRemoteMessageContent.SeenContent(messageId: message.messageId, timestamp: message.timestamp)],
            from: peer
        )
    }

    func recordSentSeen(_ message: Chat.LocalMessage, in facade: UserDataStorageTestFacade) async throws {
        try await SeenReceiptDeliveryRecorder(storageFacade: facade).recordDelivered(
            [ChatRemoteMessageContent.SeenContent(messageId: message.messageId, timestamp: message.timestamp)],
            to: peer
        )
    }

    struct SeenState: Equatable {
        let peerSeenOrder: Int64
        let lastSentSeenOrder: Int64
        let lastSentSeenTimestamp: Int64
    }

    func seenState(in facade: UserDataStorageTestFacade) async throws -> SeenState {
        try await facade.databaseService.performRead { [peer] context in
            let stored: CDChat? = try context.first(for: .chat(for: Chat.Id.person(peer).rawRepresentation))
            let chat = try #require(stored)
            return SeenState(
                peerSeenOrder: chat.peerSeenOrder,
                lastSentSeenOrder: chat.lastSentSeenOrder,
                lastSentSeenTimestamp: chat.lastSentSeenTimestamp
            )
        }
    }

    func storedMessage(_ messageId: String, in facade: UserDataStorageTestFacade) async throws -> Chat.LocalMessage? {
        try await facade.databaseService.performRead { context in
            let entity: CDChatMessage? = try context.first(for: .chatMessage(with: messageId))
            return try entity.map { try ChatMessageEntityMapper().transform(entity: $0) }
        }
    }

    func linkedMessageId(ofRequest requestId: String, in facade: UserDataStorageTestFacade) async throws -> String? {
        try await facade.databaseService.performRead { context in
            let request: CDChatRequest? = try context.first(for: .chatRequestById(requestId))
            return request?.message?.messageId
        }
    }

    func insertContact(in facade: UserDataStorageTestFacade) async throws {
        let contact = Chat.Contact(remoteContact: remoteContact, ownKeyId: ownKeyId())
        try await facade.createRepository(mapper: AnyCoreDataMapper(ChatContactMapper()))
            .saveOperation({ [contact] }, { [] })
            .asyncExecute()
    }

    func setBlocked(_ isBlocked: Bool, in facade: UserDataStorageTestFacade) async throws {
        let status = Chat.ContactBlockStatus(accountId: peer, isBlocked: isBlocked)
        try await facade.createRepository(mapper: AnyCoreDataMapper(BlockContactMapper()))
            .saveOperation({ [status] }, { [] })
            .asyncExecute()
    }

    func isBlocked(in facade: UserDataStorageTestFacade) async throws -> Bool {
        try await facade.databaseService.performRead { [peer] context in
            let contact: CDChatContact? = try context.first(for: .contact(for: peer))
            return contact?.isBlocked ?? false
        }
    }

    /// A decided request no longer links to a contact, as after the accept and decline mappers.
    func insertIncomingRequest(_ requestId: String, status: Chat.RequestStatus) async throws {
        try await sender.databaseService.performWrite { [peer] context in
            let request = try context.insertNew(CDChatRequest.self)
            request.identifier = requestId
            request.contactId = peer.toHex()
            request.timestamp = 1_000
            request.status = status.rawValue
            request.markModified()
        }
    }

    func insertOutgoingRequest(_ message: Chat.RequestMessage, in facade: UserDataStorageTestFacade) async throws {
        let newOutgoing = ChatRequest.NewOutgoing(
            message: message,
            remoteContact: remoteContact,
            pushId: nil,
            ownKeyId: ownKeyId()
        )
        try await facade.createRepository(mapper: AnyCoreDataMapper(NewOutgoingChatRequestMapper()))
            .saveOperation({ [newOutgoing] }, { [] })
            .asyncExecute()
    }

    func makeRequestStoreService() -> ChatRequestStoreService {
        ChatRequestStoreService(
            storageFacade: receiver,
            pushIdFactory: ChatPushIdFactory(
                encryptionManager: ChatEncryptionManager(entropyManager: FixedRootEntropyManager()),
                signManager: ChatSignerManager(entropyManager: FixedRootEntropyManager()),
                sessionIdFactory: PeerSessionIdFactory(),
                logger: MockLogger()
            ),
            deviceEncryptionKeyManager: StubDeviceEncryptionKeyManager()
        )
    }
}

private extension [Chat.DeviceSyncEntity] {
    func outgoingRequestStatus(of requestId: String) -> Chat.DeviceSyncOutgoingRequestStatus? {
        for case let .outgoingRequestsAdded(requests) in self {
            if let request = requests.first(where: { $0.requestId == requestId }) {
                return request.status
            }
        }
        return nil
    }
}
