import Coinage
import Foundation
import Testing
@testable import polkadot_app

struct ContactChatSubmitterTests {
    private let peerAccountId = Data(repeating: 0x0A, count: 32)
    private let memo = TransferMemo(entries: [Data(repeating: 0x0B, count: 64)], totalValue: 10)

    @Test func leftChatContactRefusesTransferWithoutSaving() async {
        let store = SpyMessageStore()
        let submitter = makeSubmitter(contact: makeContact(peerLeftAt: Date(timeIntervalSince1970: 200)), store: store)
        var onSavedRuns = 0

        await #expect(throws: TransferSubmitterError.peerLeftChat) {
            try await submitter.sendTransfer(
                memo,
                to: peerAccountId,
                messageId: "message-1",
                onSaved: { _ in onSavedRuns += 1 }
            )
        }

        #expect(store.saveCount == 0)
        #expect(onSavedRuns == 0)
    }

    @Test func contactThatHasNotLeftSavesMessageOnce() async throws {
        let store = SpyMessageStore()
        let submitter = makeSubmitter(contact: makeContact(peerLeftAt: nil), store: store)

        try await submitter.sendTransfer(
            memo,
            to: peerAccountId,
            messageId: "message-1",
            onSaved: { _ in }
        )

        #expect(store.saveCount == 1)
    }
}

private extension ContactChatSubmitterTests {
    func makeSubmitter(contact: Chat.Contact, store: SpyMessageStore) -> ContactChatSubmitter {
        ContactChatSubmitter(
            chatContactsProvider: StubContactsStorage(contact: contact),
            createMessageFactory: StubMessageFactory(),
            messageStore: store
        )
    }

    func makeContact(peerLeftAt: Date?) -> Chat.Contact {
        Chat.Contact(
            accountId: peerAccountId,
            username: "Alice",
            publicKey: Data(repeating: 0x02, count: 32),
            pin: nil,
            pushId: nil,
            pushToken: nil,
            voipPushToken: nil,
            peerPlatform: nil,
            lastOwnToken: nil,
            voipLastOwnToken: nil,
            chatRequest: nil,
            ownKeyId: .init(signKeyId: "sign-key", encryptionKeyId: "encryption-key"),
            imageData: nil,
            isBlocked: false,
            devices: [],
            pendingDevicesFanOut: false,
            addedAt: nil,
            acceptedAt: Date(timeIntervalSince1970: 100),
            peerLeftAt: peerLeftAt
        )
    }
}
