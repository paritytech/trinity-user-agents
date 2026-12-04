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
    }
}

private extension IncomingChatRequestNewestTests {
    func makeContext() throws -> IncomingChatRequestCoordinationContext {
        try IncomingChatRequestCoordinationContext(
            discoveryOwnKeyIds: [],
            matchOwnKeyIds: [],
            requestStoreService: ChatRequestStoreService(
                storageFacade: facade,
                pushIdFactory: ChatPushIdFactory(
                    encryptionManager: ChatEncryptionManager(entropyManager: FixedRootEntropyManager()),
                    signManager: ChatSignerManager(entropyManager: FixedRootEntropyManager()),
                    sessionIdFactory: PeerSessionIdFactory(),
                    logger: MockLogger()
                ),
                deviceEncryptionKeyManager: StubDeviceEncryptionKeyManager()
            ),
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

    func storedRequestId() async throws -> String? {
        try await facade.databaseService.performRead { [peerAccountId] context in
            let request = CDChatContact.fetchRequest()
            request.predicate = .contact(for: peerAccountId)
            return try context.fetch(request).first?.chatRequest?.identifier
        }
    }
}
