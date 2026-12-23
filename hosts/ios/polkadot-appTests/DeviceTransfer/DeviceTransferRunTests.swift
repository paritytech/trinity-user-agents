@testable import polkadot_app
import AsyncExtensions
import Coinage
import CryptoKit
import Foundation
import FoundationExt
import IssueMonitoring
import Keystore_iOS
import MessageExchangeKit
import Operation_iOS
import os
import PushKit
import SubstrateSdk
import Testing

@Suite(.timeLimit(.minutes(1)))
final class DeviceTransferRunTests {
    private let sender = TransferStateTestWorld()
    private let receiver = TransferStateTestWorld()
    private let senderInstallationId = Data(repeating: 0x5E, count: 32)
    private let oldDeviceKey = Curve25519.KeyAgreement.PrivateKey()
    /// Ahead of the wall clock, so every row the mappers stamp falls before the first round's end.
    private let senderDate = MockDateProvider(now: Date().addingTimeInterval(3_600))
    private let checkpointStore = DeviceTransferCheckpointStore(settingsManager: InMemorySettingsManager())
    private let claimsDropped = RecordingIssueDiagnostic()
    private let senderKeyManager = InMemoryDeviceEncryptionKeyManager()
    private let receiverKeyManager = InMemoryDeviceEncryptionKeyManager()
    private let senderCore = RecordingTransferCore(exported: .success(NftTransferSample.batch))
    private let receiverCore = RecordingTransferCore()
    private let directory = FileManager.default.temporaryDirectory
        .appendingPathComponent("DeviceTransferRunTests-\(UUID().uuidString)", isDirectory: true)
    private lazy var senderDownloads = AttachmentStore(baseDirectory: directory.appendingPathComponent("sender"))
    private lazy var receiverDownloads = AttachmentStore(baseDirectory: directory.appendingPathComponent("receiver"))

    init() async throws {
        try await sender.setup()
        try await receiver.setup()
        try senderKeyManager.importPrivateKey(oldDeviceKey.rawRepresentation)
    }

    deinit {
        try? FileManager.default.removeItem(at: directory)
    }

    @Test("The new phone ends up with the history at the old order, the old device key and the settled claims")
    func transferMovesHistoryKeyAndClaims() async throws {
        let first = try await sender.chatManager.sendMessage(.text("first"), status: .outgoing(.sent))
        let claimed = try await sender.saveTransfer(.incoming, totalValue: 6)
        try await sender.store.updateIncoming(
            messageId: claimed.messageId,
            state: IncomingTransferState(status: .failed)
        )
        let progress = DeviceSyncTestEventRecorder<DeviceTransferProgress>()
        let senderProgress = DeviceSyncTestEventRecorder<DeviceTransferProgress>()

        try await runTransfer(onProgress: { progress.record($0) }, onSenderProgress: { senderProgress.record($0) })

        #expect(try await storedOrders(in: receiver) == storedOrders(in: sender))
        #expect(try await storedOrders(in: receiver).keys.contains(first.messageId))
        let claimState = try await receiver.transfer(claimed.messageId)?.state
        #expect(claimState == .incoming(IncomingTransferState(status: .failed)))
        #expect(try receiverKeyManager.getPublicKey() == oldDeviceKey.publicKey.rawRepresentation)
        let syncing = progress.snapshot.compactMap { progress -> (applied: Int, total: Int)? in
            guard case let .syncing(applied, total) = progress else { return nil }
            return (applied, total)
        }
        let lastSyncing = try #require(syncing.last)
        #expect(lastSyncing.applied >= lastSyncing.total)
        #expect(senderProgress.snapshot.last == .syncing(applied: lastSyncing.applied, total: lastSyncing.total))
    }

    @Test("Transferring back into a phone that holds the account keeps one copy of each record and takes the changes")
    func transferIntoPopulatedPhone() async throws {
        _ = try await sender.chatManager.sendMessage(.text("first"), status: .outgoing(.sent))
        let claimed = try await sender.saveTransfer(.incoming, totalValue: 6)
        try await runTransfer()

        // A transfer back comes from another installation, so nothing resumes from a checkpoint.
        checkpointStore.clear()
        let later = try await sender.chatManager.sendMessage(.text("later"), status: .outgoing(.sent))
        try await sender.store.updateIncoming(
            messageId: claimed.messageId,
            state: IncomingTransferState(status: .failed)
        )
        try await runTransfer()

        let receiverMessages = try await storedMessages(in: receiver)
        #expect(receiverMessages.count == Set(receiverMessages.map(\.messageId)).count)
        #expect(try await storedOrders(in: receiver) == storedOrders(in: sender))
        #expect(receiverMessages.contains { $0.messageId == later.messageId })
        let claimState = try await receiver.transfer(claimed.messageId)?.state
        #expect(claimState == .incoming(IncomingTransferState(status: .failed)))
    }

    @Test("The new phone's core stores the purses, handoffs and cheques the old one exported, purses first")
    func nftDataReachesNewCore() async throws {
        try await runTransfer()

        #expect(receiverCore.appliedBatches == NftTransferSample.receivedBatches)
    }

    @Test("Attachments the new phone lacks are pulled from the old one, with progress in bytes")
    func missingAttachmentsArePulled() async throws {
        let contents = try Data.randomOrError(of: 150 * 1_024)
        let fileVariant = try makeFileVariant(size: contents.count)
        try senderDownloads.store(attachment: contents, filename: fileVariant.filename)
        try await saveAttachmentMessage(fileVariant)
        let progress = DeviceSyncTestEventRecorder<DeviceTransferProgress>()

        try await runTransfer(onProgress: { progress.record($0) })

        #expect(try receiverDownloads.loadAttachment(by: fileVariant.filename) == contents)
        let size = UInt64(contents.count)
        #expect(progress.snapshot.last == .files(DeviceTransferFileProgress(receivedBytes: size, totalBytes: size)))
    }

    @Test("A drop inside a round resumes from the last applied page; the new phone still ends with every message")
    func midRoundDropResumesFromLastPage() async throws {
        var messageIds: [String] = []
        for index in 1 ... 6 {
            let message = try await sender.chatManager.sendMessage(.text("m\(index)"), status: .outgoing(.sent))
            messageIds.append(message.messageId)
        }
        let stamps = try await pinModifiedAt(of: messageIds)

        await #expect(throws: DeviceTransferRunError.disconnected) {
            try await runTransfer(pageSize: 2, dropAfterMessageAcks: 2)
        }
        #expect(checkpointStore.checkpoint(for: senderInstallationId) == stamps[messageIds[3]])

        let secondConnection = try await runTransfer(pageSize: 2)

        #expect(await secondConnection.sentMessageIds() == Array(messageIds[3...]))
        #expect(try await Set(storedOrders(in: receiver).keys).isSuperset(of: messageIds))
    }

    @Test(
        "An accepted request's message arrives with its content, its status and the old phone's order",
        arguments: [AcceptedRequestDirection.incoming, .outgoing]
    )
    func acceptedRequestMessageIsTransferred(direction: AcceptedRequestDirection) async throws {
        let peer = try #require(sender.chatManager.peer.contact).accountId
        let content = Chat.VersionedRequestContent.welcome("hello")
        try await sender.facade.databaseService.performWrite { context in
            switch direction {
            case .incoming: try context.insertAcceptedIncomingRequest("request", content: content, peer: peer)
            case .outgoing: try context.insertAcceptedOutgoingRequest("request", content: content, peer: peer)
            }
        }
        _ = try await sender.chatManager.sendMessage(.text("later"), status: .outgoing(.sent))

        try await runTransfer()

        let request = try #require(await storedMessages(in: receiver).first { $0.messageId == "request" })
        #expect(request.content == .versionedChatRequest(content))
        #expect(request.status == direction.transferredStatus)
        #expect(try await storedOrders(in: receiver)["request"] == storedOrders(in: sender)["request"])
    }

    @Test("A chat whose peer left on the old phone is locked on the new one")
    func peerLeftIsLockedOnTheNewPhone() async throws {
        let peer = try #require(sender.chatManager.peer.contact).accountId
        try await saveIncomingLeftChat(from: peer)

        try await runTransfer()

        let contact = try await ContactsLocalStorageService(storageFacade: receiver.facade, logger: MockLogger())
            .getContact(by: peer)
            .asyncExecute()
        #expect(try #require(contact).isPeerLeft)
    }

    @Test("A reconnect resumes from the receiver's checkpoint and carries only later changes")
    func reconnectResumesFromCheckpoint() async throws {
        _ = try await sender.chatManager.sendMessage(.text("before"), status: .outgoing(.sent))
        try await runTransfer()

        await senderDate.advance(by: 10)
        let later = try await sender.chatManager.sendMessage(.text("after"), status: .outgoing(.sent))
        try await sender.setModifiedAt(senderDate.read().addingTimeInterval(-5), of: later.messageId)
        let secondConnection = try await runTransfer()

        #expect(await secondConnection.sentMessageIds() == [later.messageId])
    }

    @Test("Once chat starts after a transfer, every transferred contact is sent this phone's push token")
    func chatStartSendsNewPushToken() async throws {
        let contact = try #require(sender.chatManager.peer.contact)
        let oldPhoneToken = Data(repeating: 0x0D, count: 32)
        let newPhoneToken = Data(repeating: 0x0E, count: 32)
        try await ContactsLocalStorageService(storageFacade: sender.facade, logger: MockLogger())
            .updateOugoingSettings([.init(accountId: contact.accountId, peerPushId: nil, ownPushToken: oldPhoneToken)])
            .asyncExecute()

        try await runTransfer()
        try await startChatPush(token: newPhoneToken)

        let sentTokens = try await storedMessages(in: receiver).compactMap { message -> Data? in
            guard case let .token(content) = message.content, message.origin == .user else { return nil }
            return content.token
        }
        #expect(sentTokens.filter { $0 == newPhoneToken }.count == 1)
    }

    @Test("What the peer has seen is shown as seen on the new phone")
    func peerSeenStateIsTransferred() async throws {
        let peer = try #require(sender.chatManager.chatId.accountId)
        let seen = try await sender.chatManager.sendMessage(.text("seen"), status: .outgoing(.sent))
        try await sender.chatManager.sendMessage(.text("unseen"), status: .outgoing(.sent))
        try await SeenReceiptProcessor(storageFacade: sender.facade, logger: MockLogger()).apply(
            [ChatRemoteMessageContent.SeenContent(messageId: seen.messageId, timestamp: seen.timestamp)],
            from: peer
        )

        try await runTransfer()

        let chats = try await ChatRepositoryFactory(storageFacade: receiver.facade)
            .createRepository(forFilter: nil)
            .fetchAllOperation(with: RepositoryFetchOptions())
            .asyncExecute()
        let receiverOrder = try #require(await storedOrders(in: receiver)[seen.messageId])
        let chat = try #require(chats.first)
        #expect(chat.peerSeenOrder == receiverOrder)
        #expect(chat.peerSeenOrder > 0)
    }

    @Test("A contact's device reaches the new phone even when no chat message carries it")
    func deviceWithoutMessageIsTransferred() async throws {
        let contact = try #require(sender.chatManager.peer.contact)
        let device = Chat.PeerDevice(
            statementAccountId: Data(repeating: 0x31, count: 32),
            encryptionPublicKey: Data(repeating: 0x32, count: 32)
        )
        try await ContactsLocalStorageService(storageFacade: sender.facade, logger: MockLogger())
            .updateDeviceSettings([
                .init(accountId: contact.accountId, changes: [.changed(device, status: .active, changedAt: 1_000)])
            ])
            .asyncExecute()

        try await runTransfer()

        let transferred = try await ContactsLocalStorageService(storageFacade: receiver.facade, logger: MockLogger())
            .getContact(by: contact.accountId)
            .asyncExecute()
        #expect(transferred?.devices.contains(device) == true)
    }

    @Test("A claim whose message never arrives keeps the checkpoint where it was and is reported when dropped")
    func waitingClaimHoldsCheckpoint() async throws {
        let (senderSide, receiverSide) = await LoopbackTransferFlow.makePair()
        var controls = await senderSide.transferControls.makeAsyncIterator()
        var acks = await senderSide.acks.makeAsyncIterator()
        let receiverClient = makeReceiverClient(flow: receiverSide, requester: makeRequester(flow: receiverSide))
        let receiving = Task { try await receiverClient.run { _ in } }

        _ = try await controls.next()
        try await senderSide.sendTransferControl(
            .senderStarted(deviceEncryptionKey: oldDeviceKey.rawRepresentation, totalChanges: 1)
        )
        try await senderSide.sendUpdate(Chat.DeviceSyncUpdate(id: 1, entities: [orphanClaim()], timePoint: 0))
        _ = try await acks.next()
        try await senderSide.sendUpdate(Chat.DeviceSyncUpdate(id: 2, entities: [], timePoint: 5_000))
        _ = try await acks.next()
        try await senderSide.sendTransferControl(.senderCompleted)
        try await receiving.value

        #expect(checkpointStore.checkpoint(for: senderInstallationId) == nil)
        #expect(claimsDropped.failureCount == 1)
        #expect(claimsDropped.lastCounters == ["claims": 1])
    }

    @Test("An update that fails to apply gets no ack and keeps the checkpoint; the reconnect resends it")
    func failedUpdateIsNotAckedAndResumesOnReconnect() async throws {
        let shared = ReceiverRunState()
        let unknownPeer = Data(repeating: 0x44, count: 32)
        let entity = Chat.DeviceSyncEntity.chatsAdded([.contact(accountId: unknownPeer)])

        let first = try await startHandDrivenReceiver(state: shared)
        try await first.senderSide.sendUpdate(Chat.DeviceSyncUpdate(id: 1, entities: [entity], timePoint: 5_000))
        await #expect(throws: DeviceSyncApplyError.self) { try await first.receiving.value }
        #expect(checkpointStore.checkpoint(for: senderInstallationId) == nil)

        let second = try await startHandDrivenReceiver(state: shared)
        var acks = await second.senderSide.acks.makeAsyncIterator()
        try await second.senderSide.sendUpdate(Chat.DeviceSyncUpdate(id: 2, entities: [entity], timePoint: 5_000))
        #expect(try await acks.next() == Chat.DeviceSyncUpdateAck(id: 2))
        try await second.senderSide.sendTransferControl(.senderCompleted)
        try await second.receiving.value

        #expect(checkpointStore.checkpoint(for: senderInstallationId) == 5_000)
    }

    @Test("An update that keeps failing at the same checkpoint aborts the transfer on both phones")
    func repeatedApplyFailureAbortsBothPhones() async throws {
        let shared = ReceiverRunState(
            resolver: MockRemoteContactResolver(result: .failure(MockDeviceSyncError.entityApplicationFailed)),
            retryStrategy: DeviceTransferRetryUpdateStrategy(limit: 2)
        )
        let entity = Chat.DeviceSyncEntity.chatsAdded([.contact(accountId: Data(repeating: 0x45, count: 32))])

        let first = try await startHandDrivenReceiver(state: shared)
        try await first.senderSide.sendUpdate(Chat.DeviceSyncUpdate(id: 1, entities: [entity], timePoint: 5_000))
        await #expect(throws: DeviceSyncApplyError.self) { try await first.receiving.value }

        var second = try await startHandDrivenReceiver(state: shared)
        try await second.senderSide.sendUpdate(Chat.DeviceSyncUpdate(id: 2, entities: [entity], timePoint: 5_000))

        await #expect(throws: DeviceTransferRunError.aborted(.internalError)) { try await second.receiving.value }
        #expect(try await second.controls.next() == .abort(.internalError))
        #expect(shared.dataFailed.failureCount == 1)
    }

    @Test("A failure on the receiver's own data ends the transfer on both phones instead of reconnecting")
    func localFailureAbortsBothPhones() async throws {
        let (senderSide, receiverSide) = await LoopbackTransferFlow.makePair()
        let dataFailed = RecordingIssueDiagnostic()
        let senderClient = makeSenderClient(flow: senderSide)
        let receiverClient = makeReceiverClient(
            flow: receiverSide,
            requester: makeRequester(flow: receiverSide),
            deviceKeyManager: KeyImportFailingManager(),
            dataFailureDiagnostic: dataFailed
        )

        let sending = Task { try await senderClient.run { _ in } }

        await #expect(throws: DeviceTransferRunError.aborted(.internalError)) {
            try await receiverClient.run { _ in }
        }
        await #expect(throws: DeviceTransferRunError.aborted(.internalError)) {
            try await sending.value
        }
        #expect(dataFailed.failureCount == 1)
    }
}

private extension DeviceTransferRunTests {
    /// What a receiver keeps across reconnects: the applier memory, the retry strategy and the data diagnostic.
    struct ReceiverRunState {
        var resolver = MockRemoteContactResolver(result: .success(nil))
        var retryStrategy: any DeviceTransferRetryUpdateStrategyProtocol = DeviceTransferRetryUpdateStrategy()
        let noContactStrategy = DeviceSyncRetryOnceNoContactStrategy()
        let dataFailed = RecordingIssueDiagnostic()
    }

    struct HandDrivenReceiver {
        let senderSide: LoopbackTransferFlow
        var controls: AnyAsyncSequence<DeviceTransferControl>.AsyncIterator
        let receiving: Task<Void, Error>
    }

    /// Starts a receiver on a fresh loopback pair and plays the sender up to `senderStarted`.
    func startHandDrivenReceiver(state: ReceiverRunState) async throws -> HandDrivenReceiver {
        let (senderSide, receiverSide) = await LoopbackTransferFlow.makePair()
        var controls = await senderSide.transferControls.makeAsyncIterator()
        let client = makeReceiverClient(
            flow: receiverSide,
            requester: makeRequester(flow: receiverSide),
            dataFailureDiagnostic: state.dataFailed,
            state: state
        )
        let receiving = Task { try await client.run { _ in } }

        _ = try await controls.next()
        try await senderSide.sendTransferControl(
            .senderStarted(deviceEncryptionKey: oldDeviceKey.rawRepresentation, totalChanges: 1)
        )

        return HandDrivenReceiver(senderSide: senderSide, controls: controls, receiving: receiving)
    }

    @discardableResult
    func runTransfer(
        pageSize: Int = DeviceTransferSenderSequencer.defaultMessagePageSize,
        dropAfterMessageAcks: Int? = nil,
        onProgress: @escaping @Sendable (DeviceTransferProgress) -> Void = { _ in },
        onSenderProgress: @escaping @Sendable (DeviceTransferProgress) -> Void = { _ in }
    ) async throws -> LoopbackTransferFlow {
        let (senderSide, receiverSide) = await LoopbackTransferFlow.makePair(dropAfterMessageAcks: dropAfterMessageAcks)
        let requester = makeRequester(flow: receiverSide)
        let senderFiles = makeFileTransfer(flow: senderSide, requester: makeRequester(flow: senderSide))
        let receiverFiles = makeFileTransfer(flow: receiverSide, requester: requester)
        await senderFiles.start()
        await receiverFiles.start()

        let senderClient = makeSenderClient(flow: senderSide, pageSize: pageSize)
        let receiverClient = makeReceiverClient(flow: receiverSide, requester: requester)

        do {
            async let sending: Void = senderClient.run { event in
                if case let .progress(progress) = event { onSenderProgress(progress) }
            }
            try await receiverClient.run { event in
                if case let .progress(progress) = event { onProgress(progress) }
            }
            try await sending
        } catch {
            await senderFiles.close()
            await receiverFiles.close()
            throw error
        }

        await senderFiles.close()
        await receiverFiles.close()
        return senderSide
    }

    /// Mappers stamp `modifiedAt` from the wall clock, so a tight loop ties; distinct stamps make the order certain.
    func pinModifiedAt(of messageIds: [String]) async throws -> [String: UInt64] {
        let base = await senderDate.read().addingTimeInterval(-600)
        var stamps: [String: UInt64] = [:]

        for (offset, messageId) in messageIds.enumerated() {
            let date = base.addingTimeInterval(TimeInterval(offset))
            try await sender.setModifiedAt(date, of: messageId)
            stamps[messageId] = date.toChatTimestamp()
        }

        return stamps
    }

    func makeRequester(flow: LoopbackTransferFlow) -> DeviceSyncFileRequester {
        DeviceSyncFileRequester(flow: flow, downloadsStore: receiverDownloads, logger: MockLogger())
    }

    func makeFileTransfer(flow: LoopbackTransferFlow, requester: DeviceSyncFileRequester) -> DeviceSyncFileTransfer {
        let locator = DeviceSyncFileLocator(
            messageRepositoryFactory: ChatMessageRepositoryFactory(storageFacade: sender.facade),
            uploadsStore: senderDownloads,
            downloadsStore: senderDownloads,
            logger: MockLogger()
        )

        return DeviceSyncFileTransfer(
            flow: flow,
            provider: DeviceSyncFileProvider(flow: flow, locator: locator, logger: MockLogger()),
            requester: requester,
            registry: DeviceSyncFileChannelRegistry(),
            peerLogger: MockLogger()
        )
    }

    func makeSenderClient(
        flow: LoopbackTransferFlow,
        pageSize: Int = DeviceTransferSenderSequencer.defaultMessagePageSize
    ) -> DeviceTransferSenderClient {
        let facade = sender.facade
        let collector = DeviceSyncOutgoingChangesCollector(
            deviceRepositoryFactory: LocalDeviceRepositoryFactory(storageFacade: facade),
            contactRepositoryFactory: ChatContactRepositoryFactory(storageFacade: facade),
            messageRepositoryFactory: ChatMessageRepositoryFactory(storageFacade: facade),
            removedChatRepositoryFactory: RemovedChatRepositoryFactory(storageFacade: facade),
            chatStateCollector: DeviceSyncChatStateCollector(databaseService: facade.databaseService),
            coinageStateCollector: DeviceSyncCoinageStateCollector(databaseService: facade.databaseService),
            ownSignKeyIds: ["sign-key"]
        )

        return DeviceTransferSenderClient(
            flow: flow,
            sequencer: DeviceTransferSenderSequencer(
                collector: collector,
                nftCollector: DeviceTransferNftCollector(core: senderCore, logger: MockLogger()),
                dateProvider: senderDate,
                messagePageSize: pageSize,
                logger: MockLogger()
            ),
            dependencies: DeviceTransferSenderDependencies(
                deviceKeyManager: senderKeyManager,
                updateIdProvider: DeviceSyncUpdateIdProvider(settingsManager: InMemorySettingsManager())
            )
        )
    }

    func makeReceiverClient(
        flow: LoopbackTransferFlow,
        requester: DeviceSyncFileRequester,
        deviceKeyManager: DeviceEncryptionKeyManaging? = nil,
        dataFailureDiagnostic: IssueDiagnostic = NoopIssueDiagnostic(),
        state: ReceiverRunState = ReceiverRunState()
    ) -> DeviceTransferReceiverClient {
        let facade = receiver.facade
        let orderAllocator = InMemoryChatMessageOrderAllocator()
        let coinageStateApplier = DeviceSyncCoinageStateApplier(
            databaseService: facade.databaseService,
            coinKeyDeriver: CoinKeypairFactory(entropyManager: FixedRootEntropyManager()),
            transferStateStore: receiver.store,
            logger: MockLogger()
        )
        let updateApplier = DeviceSyncIncomingUpdateApplier(
            remoteContactResolver: state.resolver,
            noContactStrategy: state.noContactStrategy,
            contactRepositoryFactory: ChatContactRepositoryFactory(storageFacade: facade),
            chatRepositoryFactory: ChatRepositoryFactory(storageFacade: facade),
            messageRepositoryFactory: SenderOrderChatMessageRepositoryFactory(
                storageFacade: facade,
                orderAllocator: orderAllocator
            ),
            removedChatRepositoryFactory: RemovedChatRepositoryFactory(storageFacade: facade),
            chatStateApplier: DeviceSyncChatStateApplier(
                databaseService: facade.databaseService,
                remoteContactResolver: MockRemoteContactResolver(result: .success(nil)),
                orderAllocator: orderAllocator,
                logger: MockLogger()
            ),
            coinageStateApplier: coinageStateApplier,
            nftApplier: DeviceTransferNftApplier(core: receiverCore, logger: MockLogger()),
            flow: flow,
            contactsStorageService: ContactsLocalStorageService(storageFacade: facade, logger: MockLogger()),
            notificationsCleaner: StubPushNotificationsCleaner(),
            storageFacade: facade,
            peerLogger: MockLogger()
        )
        return DeviceTransferReceiverClient(
            flow: flow,
            senderInstallationId: senderInstallationId,
            dependencies: DeviceTransferReceiverDependencies(
                updateApplier: updateApplier,
                coinageStateApplier: coinageStateApplier,
                checkpointStore: checkpointStore,
                retryStrategy: state.retryStrategy,
                deviceKeyManager: deviceKeyManager ?? receiverKeyManager,
                filePuller: DeviceTransferFilePuller(
                    scanner: DeviceTransferMissingFileScanner(
                        messageRepositoryFactory: ChatMessageRepositoryFactory(storageFacade: facade),
                        downloadsStore: receiverDownloads
                    ),
                    requester: requester,
                    logger: MockLogger()
                ),
                claimsDroppedDiagnostic: claimsDropped,
                logger: MockLogger(),
                dataFailureDiagnostic: dataFailureDiagnostic
            )
        )
    }

    /// Saved as the inbox saves it, so the live mapper locks the old phone.
    func saveIncomingLeftChat(from peer: AccountId) async throws {
        let message = Chat.LocalMessage(
            messageId: "left",
            chatId: .person(peer),
            origin: .contact(peer),
            creationSource: .localDevice,
            status: .incoming(.seen),
            timestamp: 2_000,
            content: .leftChat,
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )
        let mapper = ChatMessageEntityMapper(orderAllocator: InMemoryChatMessageOrderAllocator())
        try await sender.facade.createRepository(mapper: AnyCoreDataMapper(mapper))
            .saveOperation({ [message] }, { [] })
            .asyncExecute()
    }

    func storedOrders(in world: TransferStateTestWorld) async throws -> [String: UInt64] {
        let messages = try await storedMessages(in: world)
        return Dictionary(uniqueKeysWithValues: messages.map { ($0.messageId, $0.order) })
    }

    func storedMessages(in world: TransferStateTestWorld) async throws -> [Chat.LocalMessage] {
        try await ChatMessageRepositoryFactory(storageFacade: world.facade)
            .createRepository(forFilter: nil)
            .fetchAllOperation(with: RepositoryFetchOptions())
            .asyncExecute()
    }

    /// What chat start does on the new phone: hand the established contacts to the push service.
    func startChatPush(token: Data) async throws {
        let contactsStorage = ContactsLocalStorageService(storageFacade: receiver.facade, logger: MockLogger())
        let contacts = try await contactsStorage.getEstablishedContacts().asyncExecute()
        let tokenProvider = APNSTokenProvider(logger: MockLogger())
        tokenProvider.setDeviceToken(token)
        let workQueue = DispatchQueue(label: "DeviceTransferRunTests.push")
        let operationQueue = OperationQueue()
        let pushService = ChatPushService(
            apnsTokenObserver: tokenProvider,
            pushKitService: NoVoIPPushKitService(),
            contactsStorageService: contactsStorage,
            pushIdFactory: NoPushIdFactory(),
            workQueue: workQueue,
            operationQueue: operationQueue,
            logger: MockLogger()
        )

        workQueue.sync {
            pushService.setContacts(Dictionary(uniqueKeysWithValues: contacts.map { ($0.accountId, $0) }))
        }
        await withCheckedContinuation { continuation in
            operationQueue.addBarrierBlock { continuation.resume() }
        }
        withExtendedLifetime(pushService) {}
    }

    func makeFileVariant(size: Int) throws -> ChatRemoteMessageContent.FileVariant {
        try .p2pMixnet(.init(
            identifier: Data.randomOrError(of: 32),
            claimTicket: Data.randomOrError(of: 32),
            node: .wssUrl("wss://hop.example"),
            meta: .general(.init(mimeType: "image/jpeg", fileSize: UInt32(size)))
        ))
    }

    func saveAttachmentMessage(_ fileVariant: ChatRemoteMessageContent.FileVariant) async throws {
        _ = try await sender.chatManager.sendMessage(
            .richText(.init(text: nil, attachments: [.remoteDownloadable(fileVariant)])),
            status: .incoming(.new)
        )
    }

    func orphanClaim() throws -> Chat.DeviceSyncEntity {
        let accountId = try #require(sender.chatManager.chatId.accountId)
        return .coinageMessagesStatusUpdated([
            Chat.DeviceSyncCoinageMessageStatusUpdate(
                chatId: .contact(accountId: accountId),
                messageId: "never-sent",
                status: .failed
            )
        ])
    }
}

private actor LoopbackTransferFlow: DevicePeerConnectionFlowing {
    private let incomingUpdates = AsyncStream.makeStream(of: Chat.DeviceSyncUpdate.self)
    private let incomingAcks = AsyncStream.makeStream(of: Chat.DeviceSyncUpdateAck.self)
    private let incomingControls = AsyncStream.makeStream(of: DeviceTransferControl.self)
    private let channelStates = AsyncStream.makeStream(of: DeviceSyncDataChannelState.self)
    private var fileMessageContinuations: [AsyncStream<Chat.DeviceSyncFileMessage>.Continuation] = []
    private var peer: LoopbackTransferFlow?
    private var sentUpdates: [Chat.DeviceSyncUpdate] = []
    /// Drops the link on both sides once this many message updates have been applied and acknowledged.
    private var dropAfterMessageAcks: Int?
    private var receivedMessageUpdateIds: Set<UInt32> = []
    private var messageAcks = 0
    private var isDropped = false

    static func makePair(dropAfterMessageAcks: Int? = nil) async -> (LoopbackTransferFlow, LoopbackTransferFlow) {
        let senderSide = LoopbackTransferFlow()
        let receiverSide = LoopbackTransferFlow()
        await senderSide.connect(to: receiverSide)
        await receiverSide.connect(to: senderSide)
        await receiverSide.setDropAfterMessageAcks(dropAfterMessageAcks)
        return (senderSide, receiverSide)
    }

    var updates: AnyAsyncSequence<Chat.DeviceSyncUpdate> { incomingUpdates.stream.eraseToAnyAsyncSequence() }
    var acks: AnyAsyncSequence<Chat.DeviceSyncUpdateAck> { incomingAcks.stream.eraseToAnyAsyncSequence() }
    var states: AnyAsyncSequence<DeviceSyncDataChannelState> { channelStates.stream.eraseToAnyAsyncSequence() }
    var transferControls: AnyAsyncSequence<DeviceTransferControl> {
        incomingControls.stream.eraseToAnyAsyncSequence()
    }

    /// Both the file transfer and the sender's idle wait read file messages, so each subscriber gets every one.
    var fileMessages: AnyAsyncSequence<Chat.DeviceSyncFileMessage> {
        let (stream, continuation) = AsyncStream.makeStream(of: Chat.DeviceSyncFileMessage.self)
        fileMessageContinuations.append(continuation)
        return stream.eraseToAnyAsyncSequence()
    }

    func start() async throws {}

    func sendFileMessage(_ message: Chat.DeviceSyncFileMessage) async throws {
        await peer?.receive(message)
    }

    func cancel() async {}

    func sendUpdate(_ update: Chat.DeviceSyncUpdate) async throws {
        sentUpdates.append(update)
        await peer?.receive(update)
    }

    func sendAck(_ ack: Chat.DeviceSyncUpdateAck) async throws {
        await peer?.receive(ack)

        guard receivedMessageUpdateIds.contains(ack.id) else { return }
        messageAcks += 1
        if messageAcks == dropAfterMessageAcks {
            await peer?.drop()
            drop()
        }
    }

    /// A dropped link delivers nothing more, so the peer can't apply an update that overtakes the disconnect.
    func drop() {
        isDropped = true
        channelStates.continuation.yield(.disconnected)
    }

    func sendTransferControl(_ control: DeviceTransferControl) async throws {
        await peer?.receive(control)
    }

    func sentMessageIds() -> [String] {
        sentUpdates.flatMap(\.entities).flatMap { entity -> [String] in
            guard case let .messages(messages) = entity else { return [] }
            return messages.map(\.remote.messageId)
        }
    }

    private func connect(to peer: LoopbackTransferFlow) {
        self.peer = peer
    }

    private func setDropAfterMessageAcks(_ count: Int?) {
        dropAfterMessageAcks = count
    }

    private func receive(_ update: Chat.DeviceSyncUpdate) {
        guard !isDropped else { return }
        if update.entities.contains(where: { if case .messages = $0 { true } else { false } }) {
            receivedMessageUpdateIds.insert(update.id)
        }
        incomingUpdates.continuation.yield(update)
    }

    private func receive(_ ack: Chat.DeviceSyncUpdateAck) {
        guard !isDropped else { return }
        incomingAcks.continuation.yield(ack)
    }

    private func receive(_ control: DeviceTransferControl) {
        guard !isDropped else { return }
        incomingControls.continuation.yield(control)
    }

    private func receive(_ message: Chat.DeviceSyncFileMessage) {
        fileMessageContinuations.forEach { $0.yield(message) }
    }
}

private struct NoVoIPPushKitService: PushKitServicing {
    func register(for _: Set<PKPushType>) {}

    func observeToken() -> AnyAsyncSequence<PushKitToken> {
        AsyncStream { _ in }.eraseToAnyAsyncSequence()
    }

    func token(with _: PKPushType) async -> Data? {
        nil
    }
}

private struct NoPushIdFactory: ChatPushIdMaking {
    func makePushId(peer _: MessageExchange.Peer, own _: MessageExchange.Own) -> Chat.PushId? {
        nil
    }
}

/// Stands in for the core, which keeps the device key in the app and is not built in these tests.
private final class InMemoryDeviceEncryptionKeyManager: DeviceEncryptionKeyManaging, @unchecked Sendable {
    private let key = OSAllocatedUnfairLock(initialState: Curve25519.KeyAgreement.PrivateKey())

    func getOrCreatePrivateKey() throws -> Curve25519.KeyAgreement.PrivateKey {
        key.withLock { $0 }
    }

    func getPublicKey() throws -> Data {
        try getOrCreatePrivateKey().publicKey.rawRepresentation
    }

    func importPrivateKey(_ rawKey: Data) throws {
        let imported = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: rawKey)
        key.withLock { $0 = imported }
    }
}

private struct KeyImportFailingManager: DeviceEncryptionKeyManaging {
    struct ImportError: Error {}

    func getOrCreatePrivateKey() throws -> Curve25519.KeyAgreement.PrivateKey {
        throw ImportError()
    }

    func getPublicKey() throws -> Data {
        throw ImportError()
    }

    func importPrivateKey(_: Data) throws {
        throw ImportError()
    }
}

enum AcceptedRequestDirection {
    case incoming
    case outgoing

    var transferredStatus: Chat.LocalMessage.Status {
        switch self {
        case .incoming: .incoming(.seen)
        case .outgoing: .outgoing(.delivered)
        }
    }
}
