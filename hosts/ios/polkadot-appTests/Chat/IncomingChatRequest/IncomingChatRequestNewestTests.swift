@testable import polkadot_app
import CoreData
import Foundation
import MessageExchangeKit
import Operation_iOS
import Testing

/// A peer that sent several requests, one per install, must leave only its newest request pending,
/// whatever order the requests arrive in. Accept stores that request's device, and only the newest
/// install's device still exists, so keeping an older one loses every reply.
struct IncomingChatRequestNewestTests {
    private let facade = UserDataStorageTestFacade()
    private let peerAccountId = Data(repeating: 0x07, count: 32)
    private let ownKeyId = Chat.Contact.Own(signKeyId: "//wallet//main", encryptionKeyId: "main")
    private let acceptorDevice = Chat.PeerDevice(
        statementAccountId: Data(repeating: 0x0C, count: 32),
        encryptionPublicKey: Data(repeating: 0x0D, count: 32)
    )

    @Test func newerRequestReplacesOlderAndRetiresIt() async throws {
        let store = makeStore()

        try await receive(makeRequest(timestamp: 1), store: store)
        try await receive(makeRequest(timestamp: 2), store: store)

        #expect(try await pendingRequestId() == "request-2")
        #expect(try await store.fetchByRequestId("request-1")?.status == .incoming(.cancelled))
        #expect(try await !messageExists(withId: "request-1"))
    }

    @Test func olderRequestAfterNewerIsRecordedAsCancelled() async throws {
        let store = makeStore()

        try await receive(makeRequest(timestamp: 2), store: store)
        try await receive(makeRequest(timestamp: 1), store: store)

        #expect(try await pendingRequestId() == "request-2")
        #expect(try await store.fetchByRequestId("request-1")?.status == .incoming(.cancelled))
    }

    @Test func requestWithSameTimestampKeepsStoredOne() async throws {
        let store = makeStore()

        try await receive(makeRequest(id: "first", timestamp: 1), store: store)
        try await receive(makeRequest(id: "second", timestamp: 1), store: store)

        #expect(try await pendingRequestId() == "first")
        #expect(try await store.fetchByRequestId("second")?.status == .incoming(.cancelled))
    }

    @Test func requestFromBlockedContactIsNotStored() async throws {
        let store = makeStore()
        try await receive(makeRequest(timestamp: 1), store: store)
        try await blockPeer()

        try await receive(makeRequest(timestamp: 2), store: store)

        #expect(try await pendingRequestId() == "request-1")
        #expect(try await store.fetchByRequestId("request-2") == nil)
    }

    @Test func requestForContactWithOutgoingRequestIsNotStored() async throws {
        let store = makeStore()
        try await insertContactWithOutgoingRequest(requestId: "outgoing")

        try await receive(makeRequest(timestamp: 2), store: store)

        #expect(try await pendingRequestId() == "outgoing")
        #expect(try await store.fetchByRequestId("request-2") == nil)
    }

    @Test func replaceWithOlderRequestKeepsStoredOne() async throws {
        let store = makeStore()
        try await receive(makeRequest(timestamp: 2), store: store)

        try await store.replaceRequestFromRemote(makeRequest(timestamp: 1))

        #expect(try await pendingRequestId() == "request-2")
        #expect(try await store.fetchByRequestId("request-1")?.status == .incoming(.cancelled))
    }

    @Test func acceptAfterSeveralRequestsStoresNewestDevice() async throws {
        let store = makeStore()
        try await receive(makeRequest(timestamp: 1), store: store)
        try await receive(makeRequest(timestamp: 2), store: store)

        try await store.acceptIncomingRequest(.existing(requestId: "request-2", acceptorDevice: acceptorDevice))

        #expect(try await contactDevices() == [makeDevice(timestamp: 2)])
    }

    @Test func cancelOfReplacedRequestKeepsContact() async throws {
        let context = makeContext(store: makeStore())
        try await context.handle(incomingRequest: makeRequest(timestamp: 1), ownKeyId: ownKeyId)
        try await context.handle(incomingRequest: makeRequest(timestamp: 2), ownKeyId: ownKeyId)

        try await context.handle(incomingRequest: makeCancel(requestId: "request-1", timestamp: 3), ownKeyId: ownKeyId)

        #expect(try await pendingRequestId() == "request-2")
    }

    @Test func replayedOlderRequestIsNotAcceptedAfterNewest() async throws {
        let store = makeStore()
        let context = makeContext(store: store)
        try await context.handle(incomingRequest: makeRequest(timestamp: 1), ownKeyId: ownKeyId)
        try await context.handle(incomingRequest: makeRequest(timestamp: 2), ownKeyId: ownKeyId)
        try await store.acceptIncomingRequest(.existing(requestId: "request-2", acceptorDevice: acceptorDevice))

        try await context.handle(incomingRequest: makeRequest(timestamp: 1), ownKeyId: ownKeyId)

        #expect(try await store.fetchByRequestId("request-1")?.status == .incoming(.cancelled))
        #expect(try await contactDevices() == [makeDevice(timestamp: 2)])
    }
}

private extension IncomingChatRequestNewestTests {
    func makeStore() -> ChatRequestStoreService {
        ChatRequestStoreService(
            storageFacade: facade,
            pushIdFactory: ChatPushIdFactory(
                encryptionManager: ChatEncryptionManager(entropyManager: FixedRootEntropyManager()),
                signManager: ChatSignerManager(entropyManager: FixedRootEntropyManager()),
                sessionIdFactory: PeerSessionIdFactory(),
                logger: MockLogger()
            ),
            deviceEncryptionKeyManager: StubDeviceEncryptionKeyManager()
        )
    }

    /// The coordinator never receives contacts, so every request is routed as if the contacts
    /// stream were lagging behind the writes.
    func makeContext(store: ChatRequestStoreService) -> IncomingChatRequestCoordinationContext {
        IncomingChatRequestCoordinationContext(
            discoveryOwnKeyIds: [],
            matchOwnKeyIds: [],
            requestStoreService: store,
            contactsStorageService: ContactsLocalStorageService(storageFacade: facade, logger: MockLogger()),
            remoteContactResolver: MockRemoteContactResolver(result: .success(try? makeRemoteContact())),
            chatRemovalCleanup: SpyChatRemovalCleanupService()
        )
    }

    func receive(_ request: ChatRequest.ValidatedRemoteModel, store: ChatRequestStoreService) async throws {
        try await store.newIncomingRequestFromRemote(request, contact: makeRemoteContact(), ownKeyId: ownKeyId)
    }

    func makeRemoteContact() throws -> Chat.RemoteContact {
        try Chat.RemoteContact(
            accountId: peerAccountId,
            username: "peer",
            chatPublicKey: Chat.PublicKey(rawData: Data(repeating: 0x02, count: 32)),
            imageData: nil
        )
    }

    /// Each timestamp stands for a separate install of the peer, with its own device.
    func makeDevice(timestamp: UInt64) -> Chat.PeerDevice {
        Chat.PeerDevice(
            statementAccountId: Data(repeating: UInt8(timestamp), count: 32),
            encryptionPublicKey: Data(repeating: UInt8(0x10 + timestamp), count: 32)
        )
    }

    func makeRequest(id: String? = nil, timestamp: UInt64) -> ChatRequest.ValidatedRemoteModel {
        let device = makeDevice(timestamp: timestamp)
        let content = Chat.RequestContentV2(
            identityProof: Chat.IdentityProof(
                identityAccountId: peerAccountId,
                proof: Data(repeating: 0x09, count: 32)
            ),
            deviceEncPubKey: device.encryptionPublicKey,
            pushToken: nil,
            welcomeMessage: nil
        )

        return ChatRequest.ValidatedRemoteModel(
            message: Chat.RequestMessage(
                messageId: id ?? "request-\(timestamp)",
                timestamp: timestamp,
                content: .v2(content)
            ),
            peerAccountId: peerAccountId,
            peerStatementAccountId: device.statementAccountId
        )
    }

    func makeCancel(requestId: String, timestamp: UInt64) -> ChatRequest.ValidatedRemoteModel {
        let identityProof = Chat.IdentityProof(
            identityAccountId: peerAccountId,
            proof: Data(repeating: 0x09, count: 32)
        )

        return ChatRequest.ValidatedRemoteModel(
            message: Chat.RequestMessage(
                messageId: requestId,
                timestamp: timestamp,
                content: .cancel(Chat.RequestContentCancel(identityProof: identityProof))
            ),
            peerAccountId: peerAccountId,
            peerStatementAccountId: peerAccountId
        )
    }

    func blockPeer() async throws {
        let status = Chat.ContactBlockStatus(accountId: peerAccountId, isBlocked: true)

        try await facade.createRepository(mapper: AnyCoreDataMapper(BlockContactMapper()))
            .saveOperation({ [status] }, { [] })
            .asyncExecute()
    }

    func insertContactWithOutgoingRequest(requestId: String) async throws {
        try await facade.databaseService.performWrite { [peerAccountId] context in
            let contact = CDChatContact(context: context)
            contact.identifier = peerAccountId.toHex()
            contact.username = "peer"
            contact.publicKey = Data(repeating: 0x02, count: 32)
            contact.ownSignKeyId = "//wallet//main"

            let request = CDChatRequest(context: context)
            request.identifier = requestId
            request.contactId = peerAccountId.toHex()
            request.timestamp = 1
            request.status = Chat.RequestStatus.outgoing(.pending).rawValue
            request.contact = contact
        }
    }

    func pendingRequestId() async throws -> String? {
        try await facade.databaseService.performRead { [peerAccountId] context in
            let contact: CDChatContact? = try context.first(for: .contact(for: peerAccountId))
            return contact?.chatRequest?.identifier
        }
    }

    func messageExists(withId messageId: String) async throws -> Bool {
        try await facade.databaseService.performRead { context in
            let message: CDChatMessage? = try context.first(for: .chatMessage(with: messageId))
            return message != nil
        }
    }

    func contactDevices() async throws -> [Chat.PeerDevice] {
        try await facade.databaseService.performRead { [peerAccountId] context in
            let contact: CDChatContact? = try context.first(for: .contact(for: peerAccountId))
            let devices = contact?.devices as? Set<CDContactDevice> ?? []

            return devices.compactMap { device in
                guard let accountId = device.statementAccountId, let key = device.encryptionPublicKey else {
                    return nil
                }
                return Chat.PeerDevice(statementAccountId: accountId, encryptionPublicKey: key)
            }
        }
    }
}
