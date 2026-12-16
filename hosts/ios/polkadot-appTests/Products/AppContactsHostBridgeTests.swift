import Testing
import Foundation
import Operation_iOS
import Products
import SubstrateSdk
import TrUAPIHost
import UIKitExt
@testable import polkadot_app

/// The bridge lists the usernames of the contacts the picker would offer, from
/// the latest snapshot or the store before one arrives.
struct AppContactsHostBridgeTests {
    @Test("A known handle stops resolving when the contact is blocked")
    func blockedContactInvalidatesHandle() throws {
        let bridge = makeBridge()
        let key = Data(repeating: 0x11, count: 32)
        let lookup = try HostContactLookup(handleKey: key, handles: [alice.blake2b32WithKey(key)])
        bridge.update(contacts: [makeContact(accountId: alice)])
        #expect(try bridge.contacts(lookup: lookup).accounts == [alice])

        bridge.update(contacts: [makeContact(accountId: alice, isBlocked: true)])
        #expect(try bridge.contacts(lookup: lookup).accounts == [nil])
    }

    @Test("Usernames leave out blocked contacts and contacts without one")
    func listsUnblockedUsernames() throws {
        let bridge = makeBridge()
        bridge.update(contacts: [
            makeContact(accountId: alice, username: "alice.07"),
            makeContact(accountId: bob, username: "bob", isBlocked: true),
            makeContact(accountId: carol, username: "")
        ])

        let listing = try bridge.contactUsernames(productId: ProductId("dim2.dot"))

        #expect(listing == .listed(usernames: ["alice.07"]))
    }

    @Test("Before the first snapshot usernames come from the store, and nothing is kept")
    func listsStoredUsernamesBeforeTheFirstSnapshot() throws {
        let repositoryFactory = MockChatContactRepositoryFactory()
        save([
            makeContact(accountId: alice, username: "alice.07"),
            makeContact(accountId: bob, username: "bob", isBlocked: true),
            makeContact(accountId: carol, username: "")
        ], to: repositoryFactory)
        let bridge = makeBridge(repositoryFactory: repositoryFactory)

        let first = try bridge.contactUsernames(productId: ProductId("dim2.dot"))
        save([makeContact(accountId: alice, username: "alice.08")], to: repositoryFactory)
        let second = try bridge.contactUsernames(productId: ProductId("dim2.dot"))

        #expect([first, second] == [.listed(usernames: ["alice.07"]), .listed(usernames: ["alice.08"])])
    }

    @Test("Before the first snapshot usernames are read from the contacts store only")
    func storedUsernamesAreReadWithTheContactFilter() throws {
        let repositoryFactory = MockChatContactRepositoryFactory()
        let bridge = makeBridge(repositoryFactory: repositoryFactory)

        _ = try bridge.contactUsernames(productId: ProductId("dim2.dot"))

        #expect(repositoryFactory.filters == [NSPredicate.isContact()])
    }

    private func makeBridge(
        repositoryFactory: ChatContactRepositoryMaking = MockChatContactRepositoryFactory()
    ) -> AppContactsHostBridge {
        AppContactsHostBridge(
            repositoryFactory: repositoryFactory,
            operationQueue: OperationQueue(),
            routerFacade: UnusedRouters()
        )
    }

    private func save(_ contacts: [Chat.Contact], to repositoryFactory: ChatContactRepositoryMaking) {
        let operation = repositoryFactory.createRepository(forFilter: nil).saveOperation({ contacts }, { [] })
        OperationQueue().addOperations([operation], waitUntilFinished: true)
    }
}

private let alice = Data(repeating: 0xA1, count: 32)
private let bob = Data(repeating: 0xB0, count: 32)
private let carol = Data(repeating: 0xC0, count: 32)

/// Listing usernames never presents UI, so nothing here is reached.
private final class UnusedRouters: ProductRoutersFacadeProtocol {
    var productsRouter: ProductsRouter { fatalError("listing usernames presents no UI") }
    var navigationRouter: ProductsNavigationRouting { fatalError("listing usernames presents no UI") }

    @MainActor func setPresentationView(_: ControllerBackedProtocol) {}
}

private func makeContact(
    accountId: AccountId,
    username: String = "test_user",
    isBlocked: Bool = false
) -> Chat.Contact {
    Chat.Contact(
        accountId: accountId,
        username: username,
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
