import Testing
import Foundation
import Operation_iOS
import SubstrateSdk
@testable import polkadot_app

/// The bridge answers from the snapshots the observer hands it, so every
/// snapshot the store delivers has to reach it, blocked contacts included (the
/// bridge drops those itself).
struct ContactsSnapshotObserverTests {
    @Test("Every snapshot reaches the bridge")
    func everySnapshotIsForwarded() {
        let factory = FakeContactDataProviderFactory()
        var delivered: [[Chat.Contact]] = []
        let observer = ContactsSnapshotObserver(
            dataProviderFactory: factory,
            logger: Logger.shared
        ) { contacts in
            delivered.append(contacts)
        }
        _ = observer

        factory.deliver([makeContact(accountId: alice)])
        factory.deliver([makeContact(accountId: alice), makeContact(accountId: bob, isBlocked: true)])

        #expect(delivered.map { $0.map(\.accountId) } == [[alice], [alice, bob]])
    }
}

private let alice = Data(repeating: 0xA1, count: 32)
private let bob = Data(repeating: 0xB0, count: 32)

/// Hands each snapshot straight to the subscriber, so a test drives the store.
private final class FakeContactDataProviderFactory: ChatContactDataProviderMaking {
    private var update: (([Chat.Contact]) -> Void)?

    func deliver(_ contacts: [Chat.Contact]) {
        update?(contacts)
    }

    func createAllContactsProvider() -> StreamableProvider<Chat.Contact> {
        fatalError("not used by the observer")
    }

    func subscribeContactsSnapshot(
        for _: NSPredicate?,
        deliverOn _: DispatchQueue,
        update: @escaping ([Chat.Contact]) -> Void,
        failure _: @escaping (Error) -> Void
    ) -> AnyObject {
        self.update = update
        return NSObject()
    }

    func subscribeChatsSnapshot(
        for _: NSPredicate?,
        mergesRustRooms _: Bool,
        deliverOn _: DispatchQueue,
        update _: @escaping ([Chat.LocalModel]) -> Void,
        failure _: @escaping (Error) -> Void
    ) -> AnyObject {
        NSObject()
    }
}

private func makeContact(accountId: AccountId, isBlocked: Bool = false) -> Chat.Contact {
    Chat.Contact(
        accountId: accountId,
        username: "test_user",
        publicKey: Data(repeating: 0, count: 32),
        pin: nil,
        pushId: nil,
        pushToken: nil,
        voipPushToken: nil,
        peerPlatform: nil,
        lastOwnToken: nil,
        voipLastOwnToken: nil,
        chatRequest: nil,
        ownKeyId: Chat.Contact.Own(signKeyId: "", encryptionKeyId: ""),
        imageData: nil,
        isBlocked: isBlocked,
        devices: [],
        pendingDevicesFanOut: false,
        addedAt: nil,
        acceptedAt: nil
    )
}
