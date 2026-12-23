@testable import polkadot_app
import Foundation
import IssueMonitoring
import Keystore_iOS
import Operation_iOS
import SubstrateSdk
import Testing

@Suite(.timeLimit(.minutes(1)))
struct DeviceTransferReceiverRulesTests {
    private let world = TransferStateTestWorld()
    private let allocator = InMemoryChatMessageOrderAllocator()

    init() async throws {
        try await world.setup()
    }

    @Test("Transferred messages keep the sender's order, and a message written afterwards sorts after them")
    func transferredMessagesKeepSenderOrder() async throws {
        try await saveTransferred([makeMessage("first", order: 50), makeMessage("second", order: 70)])
        try await saveLocal(makeMessage("local", order: 0, creationSource: .localDevice))

        let orders = try await storedOrders()
        #expect(orders["first"] == 50)
        #expect(orders["second"] == 70)
        #expect(try #require(orders["local"]) > 70)
    }

    @Test("Synced acceptance and device messages leave a contact's devices to contactDevicesChanged")
    func syncedMessagesDontChangeDevices() async throws {
        let device = Chat.PeerDevice(
            statementAccountId: Data(repeating: 0x21, count: 32),
            encryptionPublicKey: Data(repeating: 0x22, count: 32)
        )
        let contacts = ContactsLocalStorageService(storageFacade: world.facade, logger: MockLogger())
        let messages = try [
            makeAcceptance(device: device),
            makeDeviceChange(
                .deviceAdded(.init(
                    statementAccountId: device.statementAccountId,
                    encryptionPublicKey: device.encryptionPublicKey
                )),
                order: 2,
                timestamp: 3_000
            )
        ]

        try await makeUpdateApplier(contacts: contacts).apply(
            Chat.DeviceSyncUpdate(id: 1, entities: [.messages(messages)], timePoint: 4_000)
        )

        let stored = try await contacts.getContact(by: peerAccountId()).asyncExecute()
        #expect(stored?.devices == [])
    }

    @Test("A failed entity fails the update before the ack, and the entities after it are not applied")
    func failedContactResolutionFailsTheUpdateWithoutAck() async throws {
        let flow = MockDevicePeerConnectionFlow(startResult: .success(()))
        let applier = makeUpdateApplier(
            resolver: MockRemoteContactResolver(result: .failure(MockDeviceSyncError.entityApplicationFailed)),
            flow: flow
        )
        let update = try Chat.DeviceSyncUpdate(
            id: 1,
            entities: [.chatsAdded([.contact(accountId: unknownPeer)]), .messages([makeText("after", order: 1)])],
            timePoint: 4_000
        )

        await #expect(throws: DeviceSyncApplyError.self) { try await applier.apply(update) }

        #expect(await flow.sentAcks.isEmpty)
        #expect(try await storedOrders()["after"] == nil)
    }

    @Test("A contact the chain returns nothing for fails the update once, then is skipped on the resend")
    func unresolvableContactIsRetriedOnceThenSkipped() async throws {
        let strategy = DeviceSyncRetryOnceNoContactStrategy()
        let flow = MockDevicePeerConnectionFlow(startResult: .success(()))
        let diagnostic = RecordingIssueDiagnostic()
        let applier = try makeUpdateApplier(
            resolver: MockRemoteContactResolver(results: [knownPeer: .success(knownRemoteContact)]),
            flow: flow,
            noContactStrategy: strategy,
            diagnostic: diagnostic
        )
        let update = Chat.DeviceSyncUpdate(
            id: 1,
            entities: [.chatsAdded([.contact(accountId: knownPeer), .contact(accountId: unknownPeer)])],
            timePoint: 4_000
        )

        await #expect(throws: DeviceSyncApplyError.self) { try await applier.apply(update) }
        #expect(await flow.sentAcks.isEmpty)

        try await applier.apply(update)

        #expect(await flow.sentAcks == [Chat.DeviceSyncUpdateAck(id: 1)])
        #expect(try await storedContact(knownPeer) != nil)
        #expect(try await storedContact(unknownPeer) == nil)
        #expect(diagnostic.lastCounters == ["contacts": 1])
    }

    @Test("NFT data the core doesn't store is skipped, so the messages after it arrive and the update is acknowledged")
    func unstoredNftDataDoesNotFailTheUpdate() async throws {
        let flow = MockDevicePeerConnectionFlow(startResult: .success(()))
        let diagnostic = RecordingIssueDiagnostic()
        let applier = makeUpdateApplier(
            flow: flow,
            core: RecordingTransferCore(applied: .failure(DeviceTransferCoreError.released)),
            diagnostic: diagnostic
        )
        let purse = Chat.DeviceSyncNftPurse(id: 3, name: "Tickets", ownerTag: Data(), highestIndices: [])
        let update = try Chat.DeviceSyncUpdate(
            id: 1,
            entities: [.nftPurses([purse]), .messages([makeText("after", order: 1)])],
            timePoint: 4_000
        )

        try await applier.apply(update)

        #expect(await flow.sentAcks == [Chat.DeviceSyncUpdateAck(id: 1)])
        #expect(try await storedOrders()["after"] != nil)
        #expect(diagnostic.lastCounters == ["nftPurses": 1])
    }

    @Test("Messages of a skipped contact are the only ones lost from their page")
    func unresolvableContactLosesOnlyItsOwnMessages() async throws {
        let strategy = DeviceSyncRetryOnceNoContactStrategy()
        let flow = MockDevicePeerConnectionFlow(startResult: .success(()))
        let diagnostic = RecordingIssueDiagnostic()
        let applier = try makeUpdateApplier(
            resolver: MockRemoteContactResolver(results: [knownPeer: .success(knownRemoteContact)]),
            flow: flow,
            noContactStrategy: strategy,
            diagnostic: diagnostic
        )
        try await skipUnknownPeer(with: applier)
        let page = try Chat.DeviceSyncUpdate(
            id: 2,
            entities: [.messages([
                makeText("known", order: 1, peer: knownPeer),
                makeText("unknown", order: 2, peer: unknownPeer)
            ])],
            timePoint: 4_001
        )

        try await applier.apply(page)

        let orders = try await storedOrders()
        #expect(orders["known"] == 1)
        #expect(orders["unknown"] == nil)
        #expect(await flow.sentAcks.last == Chat.DeviceSyncUpdateAck(id: 2))
        #expect(diagnostic.lastCounters == ["messages": 1])
    }

    @Test("A contact that resolves is forgotten, so a later nil for it is retried again instead of skipped")
    func resolvedContactIsForgotten() async throws {
        let strategy = DeviceSyncRetryOnceNoContactStrategy()
        let flow = MockDevicePeerConnectionFlow(startResult: .success(()))
        let nilResolver = makeUpdateApplier(
            resolver: MockRemoteContactResolver(result: .success(nil)),
            flow: flow,
            noContactStrategy: strategy
        )
        let resolving = try makeUpdateApplier(
            resolver: MockRemoteContactResolver(result: .success(knownRemoteContact)),
            flow: flow,
            noContactStrategy: strategy
        )
        let added = Chat.DeviceSyncUpdate(
            id: 1,
            entities: [.chatsAdded([.contact(accountId: knownPeer)])],
            timePoint: 1
        )
        let removed = Chat.DeviceSyncUpdate(
            id: 2,
            entities: [.chatsRemoved([.contact(accountId: knownPeer)])],
            timePoint: 2
        )

        await #expect(throws: DeviceSyncApplyError.self) { try await nilResolver.apply(added) }
        try await resolving.apply(added)
        try await nilResolver.apply(removed)

        await #expect(throws: DeviceSyncApplyError.self) { try await nilResolver.apply(added) }
    }

    @Test("The checkpoint belongs to the sender installation that set it")
    func checkpointIsPerSender() {
        let store = DeviceTransferCheckpointStore(settingsManager: InMemorySettingsManager())
        let sender = Data(repeating: 0x01, count: 32)

        store.save(1_000, senderInstallationId: sender)

        #expect(store.checkpoint(for: sender) == 1_000)
        #expect(store.checkpoint(for: Data(repeating: 0x02, count: 32)) == nil)
        store.clear()
        #expect(store.checkpoint(for: sender) == nil)
    }
}

private extension DeviceTransferReceiverRulesTests {
    var knownPeer: AccountId { Data(repeating: 0x31, count: 32) }
    var unknownPeer: AccountId { Data(repeating: 0x32, count: 32) }

    var knownRemoteContact: Chat.RemoteContact {
        get throws {
            try Chat.RemoteContact(
                accountId: knownPeer,
                username: "known",
                chatPublicKey: Chat.PublicKey(rawData: Data(repeating: 0x33, count: 32)),
                imageData: nil
            )
        }
    }

    func peerAccountId() throws -> Data {
        try #require(world.chatManager.chatId.accountId)
    }

    func skipUnknownPeer(with applier: DeviceSyncIncomingUpdateApplier) async throws {
        let update = Chat.DeviceSyncUpdate(
            id: 1,
            entities: [.chatsAdded([.contact(accountId: knownPeer), .contact(accountId: unknownPeer)])],
            timePoint: 4_000
        )
        await #expect(throws: DeviceSyncApplyError.self) { try await applier.apply(update) }
        try await applier.apply(update)
    }

    func makeText(_ messageId: String, order: UInt64, peer: AccountId? = nil) throws -> Chat.DeviceSyncWireMessage {
        try Chat.DeviceSyncWireMessage(
            remote: Chat.RemoteMessage(
                messageId: messageId,
                timestamp: 1_000 + order,
                versioned: .v1(Chat.RemoteMessageContentV1(content: .text(messageId)))
            ),
            peerId: peer ?? peerAccountId(),
            status: .incoming(.seen),
            order: order
        )
    }

    func storedContact(_ accountId: AccountId) async throws -> Chat.Contact? {
        try await ChatContactRepositoryFactory(storageFacade: world.facade)
            .createRepository(forFilter: nil)
            .fetchOperation(by: { accountId.toHex() }, options: .init())
            .asyncExecute()
    }

    func makeMessage(
        _ messageId: String,
        order: UInt64,
        creationSource: Chat.LocalMessage.CreationSource = .deviceSync
    ) -> Chat.LocalMessage {
        Chat.LocalMessage(
            messageId: messageId,
            chatId: world.chatManager.chatId,
            origin: .user,
            creationSource: creationSource,
            status: .outgoing(.sent),
            timestamp: 1_000 + order,
            content: .text(messageId),
            reactions: [],
            compactionId: nil,
            relatedMessages: [],
            order: order
        )
    }

    func makeUpdateApplier(
        contacts: ContactsLocalStorageServicing? = nil,
        resolver: MockRemoteContactResolver = MockRemoteContactResolver(result: .success(nil)),
        flow: MockDevicePeerConnectionFlow = MockDevicePeerConnectionFlow(startResult: .success(())),
        noContactStrategy: any DeviceSyncNoContactStrategyProtocol = DeviceSyncRetryOnceNoContactStrategy(),
        core: DeviceTransferCore? = nil,
        diagnostic: IssueDiagnostic = NoopIssueDiagnostic()
    ) -> DeviceSyncIncomingUpdateApplier {
        DeviceSyncIncomingUpdateApplier(
            remoteContactResolver: resolver,
            noContactStrategy: noContactStrategy,
            contactRepositoryFactory: ChatContactRepositoryFactory(storageFacade: world.facade),
            chatRepositoryFactory: ChatRepositoryFactory(storageFacade: world.facade),
            messageRepositoryFactory: SenderOrderChatMessageRepositoryFactory(
                storageFacade: world.facade,
                orderAllocator: allocator
            ),
            removedChatRepositoryFactory: RemovedChatRepositoryFactory(storageFacade: world.facade),
            chatStateApplier: DeviceSyncChatStateApplier(
                databaseService: world.facade.databaseService,
                remoteContactResolver: MockRemoteContactResolver(result: .success(nil)),
                logger: MockLogger()
            ),
            coinageStateApplier: EmptyCoinageStateApplier(),
            nftApplier: core.map { DeviceTransferNftApplier(core: $0, logger: MockLogger()) },
            flow: flow,
            contactsStorageService: contacts
                ?? ContactsLocalStorageService(storageFacade: world.facade, logger: MockLogger()),
            notificationsCleaner: StubPushNotificationsCleaner(),
            storageFacade: world.facade,
            skippedEntityDiagnostic: diagnostic,
            peerLogger: MockLogger()
        )
    }

    func makeAcceptance(device: Chat.PeerDevice) throws -> Chat.DeviceSyncWireMessage {
        try Chat.DeviceSyncWireMessage(
            remote: Chat.RemoteMessage(
                messageId: "acceptance",
                timestamp: 2_000,
                versioned: .v1(Chat.RemoteMessageContentV1(
                    content: .multiChatAccepted(.init(requestId: "never-seen-here", device: device))
                ))
            ),
            peerId: peerAccountId(),
            status: .incoming(.seen),
            order: 1
        )
    }

    func makeDeviceChange(
        _ content: Chat.RemoteMessageContentV1.MessageContent,
        order: UInt64,
        timestamp: UInt64
    ) throws -> Chat.DeviceSyncWireMessage {
        try Chat.DeviceSyncWireMessage(
            remote: Chat.RemoteMessage(
                messageId: "device-change-\(order)",
                timestamp: timestamp,
                versioned: .v1(Chat.RemoteMessageContentV1(content: content))
            ),
            peerId: peerAccountId(),
            status: .incoming(.seen),
            order: order
        )
    }

    func saveTransferred(_ messages: [Chat.LocalMessage]) async throws {
        try await SenderOrderChatMessageRepositoryFactory(storageFacade: world.facade, orderAllocator: allocator)
            .createRepository(forFilter: nil)
            .saveOperation({ messages }, { [] })
            .asyncExecute()
    }

    func saveLocal(_ message: Chat.LocalMessage) async throws {
        try await world.facade
            .createRepository(mapper: AnyCoreDataMapper(ChatMessageEntityMapper(orderAllocator: allocator)))
            .saveOperation({ [message] }, { [] })
            .asyncExecute()
    }

    func storedOrders() async throws -> [String: UInt64] {
        let messages = try await ChatMessageRepositoryFactory(storageFacade: world.facade)
            .createRepository(forFilter: nil)
            .fetchAllOperation(with: RepositoryFetchOptions())
            .asyncExecute()
        return Dictionary(uniqueKeysWithValues: messages.map { ($0.messageId, $0.order) })
    }
}
