@testable import polkadot_app
import CoreData
import Foundation
import MessageExchangeKit
import Testing

/// A peer that sent several requests, for example from earlier installs, keeps only its newest one,
/// whatever order the requests arrive in and however far the contacts stream lags behind.
struct IncomingChatRequestNewestTests {
    private let facade = UserDataStorageTestFacade()
    private let peerAccountId = Data(repeating: 0x07, count: 32)
    private let ownKeyId = Chat.Contact.Own(signKeyId: "//wallet//main", encryptionKeyId: "")

    @Test(
        "The newest request from a peer is kept whatever the arrival order",
        arguments: [[2, 3, 1], [1, 2, 3], [3, 2, 1], [2, 1, 3]]
    )
    func newestRequestIsKept(timestamps: [UInt64]) async throws {
        // Given
        let context = try makeContext()

        // When
        for timestamp in timestamps {
            try await context.handle(incomingRequest: makeRemoteRequest(timestamp: timestamp), ownKeyId: ownKeyId)
        }

        // Then
        #expect(try await storedRequestId() == "request-3")
        #expect(try await unreadMessageCount() == 1)
    }

    @Test("A cancel for a request a newer one replaced keeps the contact and the newer request")
    func cancelOfReplacedRequestKeepsNewerRequest() async throws {
        // Given
        let context = try makeContext()
        try await context.handle(incomingRequest: makeRemoteRequest(timestamp: 1), ownKeyId: ownKeyId)
        try await context.handle(incomingRequest: makeRemoteRequest(timestamp: 2), ownKeyId: ownKeyId)

        // When
        try await context.handle(incomingRequest: makeCancel(requestId: "request-1", timestamp: 3), ownKeyId: ownKeyId)

        // Then
        #expect(try await storedRequestId() == "request-2")
    }

    @Test("An older request replayed after the newest was accepted is not accepted")
    func replayedOlderRequestIsNotAcceptedAfterNewest() async throws {
        // Given
        let store = makeStore()
        let context = try makeContext(store: store)
        try await context.handle(incomingRequest: makeRemoteRequest(timestamp: 2), ownKeyId: ownKeyId)
        try await context.handle(incomingRequest: makeRemoteRequest(timestamp: 1), ownKeyId: ownKeyId)
        try await store.acceptIncomingRequest(
            .existing(requestId: "request-2", acceptorDevice: store.buildLocalAcceptorDevice())
        )

        // When
        try await context.handle(incomingRequest: makeRemoteRequest(timestamp: 1), ownKeyId: ownKeyId)

        // Then
        #expect(try await store.fetchByRequestId("request-1")?.status == .incoming(.cancelled))
        #expect(try await store.fetchByRequestId("request-2")?.status == .incoming(.accepted))
    }
}

private extension IncomingChatRequestNewestTests {
    func makeStore() -> ChatRequestStoreService {
        let entropyManager = FixedRootEntropyManager()

        return ChatRequestStoreService(
            storageFacade: facade,
            pushIdFactory: ChatPushIdFactory(
                encryptionManager: ChatEncryptionManager(entropyManager: entropyManager),
                signManager: ChatSignerManager(entropyManager: entropyManager),
                sessionIdFactory: PeerSessionIdFactory(),
                logger: MockLogger()
            ),
            deviceEncryptionKeyManager: StubDeviceEncryptionKeyManager(),
            encryptionManager: ChatEncryptionManager(entropyManager: entropyManager),
            walletRepo: MockWalletManagerRepository(entropyManager: entropyManager)
        )
    }

    func makeContext(store: ChatRequestStoreService? = nil) throws -> IncomingChatRequestCoordinationContext {
        try IncomingChatRequestCoordinationContext(
            discoveryOwnKeyIds: [],
            matchOwnKeyIds: [],
            requestStoreService: store ?? makeStore(),
            contactsStorageService: ContactsLocalStorageService(storageFacade: facade, logger: MockLogger()),
            remoteContactResolver: MockRemoteContactResolver(
                result: .success(
                    Chat.RemoteContact(
                        accountId: peerAccountId,
                        username: "peer",
                        chatPublicKey: Chat.PublicKey(rawData: Data(repeating: 0x02, count: 32)),
                        imageData: nil
                    )
                )
            ),
            chatRemovalCleanup: SpyChatRemovalCleanupService()
        )
    }

    func makeRemoteRequest(timestamp: UInt64) -> ChatRequest.ValidatedRemoteModel {
        ChatRequest.ValidatedRemoteModel(
            message: Chat.RequestMessage(
                messageId: "request-\(timestamp)",
                timestamp: timestamp,
                content: .v1(Chat.RequestContentV1(pushToken: nil, welcomeMessage: nil))
            ),
            peerAccountId: peerAccountId,
            peerStatementAccountId: peerAccountId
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

    func unreadMessageCount() async throws -> Int {
        try await facade.databaseService.performRead { context in
            let request = CDChatMessage.fetchRequest()
            request.predicate = .byStatus(.incoming(.new))
            return try context.count(for: request)
        }
    }

    func storedRequestId() async throws -> String? {
        try await facade.databaseService.performRead { [peerAccountId] context in
            let request = CDChatContact.fetchRequest()
            request.predicate = .contact(for: peerAccountId)
            return try context.fetch(request).first?.chatRequest?.identifier
        }
    }
}
