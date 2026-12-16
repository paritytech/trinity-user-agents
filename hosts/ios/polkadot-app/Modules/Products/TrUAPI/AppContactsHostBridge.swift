import Foundation
import Operation_iOS
import Products
import SubstrateSdk
import TrUAPIHost

/// Resolves private contact handles, draws the picker and lists game usernames.
///
/// Answers from the latest contact snapshot ``ContactsSnapshotObserver`` hands
/// it. Only before the first snapshot arrives does it fetch, and the picker
/// does that without blocking.
final class AppContactsHostBridge: ContactsHostBridge, @unchecked Sendable {
    private let repositoryFactory: ChatContactRepositoryMaking
    private let operationQueue: OperationQueue
    private let routerFacade: ProductRoutersFacadeProtocol

    private let lock = NSLock()
    /// Unblocked contacts' accounts, from the latest snapshot.
    private var accounts: [Data]?
    /// Usernames of the unblocked contacts, from the latest snapshot.
    private var usernames: [String]?
    private var indexes: [Data: [Data: Data]] = [:]
    private static let maxHandleIndexes = 16

    init(
        repositoryFactory: ChatContactRepositoryMaking,
        operationQueue: OperationQueue,
        routerFacade: ProductRoutersFacadeProtocol
    ) {
        self.repositoryFactory = repositoryFactory
        self.operationQueue = operationQueue
        self.routerFacade = routerFacade
    }

    /// Take the latest contacts.
    func update(contacts: [Chat.Contact]) {
        let unblocked = Self.unblocked(contacts)
        let unblockedAccounts = unblocked.map(\.accountId)
        let unblockedUsernames = Self.usernames(of: unblocked)
        lock.lock()
        if accounts != unblockedAccounts { indexes.removeAll(keepingCapacity: true) }
        accounts = unblockedAccounts
        usernames = unblockedUsernames
        lock.unlock()
    }

    /// Draws the picker over whatever is on screen and waits for the user.
    ///
    /// The names are read by the picker and never leave the host: what goes
    /// back is the account of the one person chosen, which the core turns into
    /// a handle. A dismissal is its own answer, so a product can tell "not now"
    /// from "this host has no picker".
    ///
    /// The list is read here only to answer an empty one without a sheet. The
    /// picker is the chat contact search, which reads the same store, so who is
    /// offered is decided in one place.
    func pickContact(productId: ProductId) async throws -> HostContactPick {
        if try await currentAccounts().isEmpty { return .noContacts }

        let picked: AccountId? = await awaitDecision(cancelled: nil) { [routerFacade] pending in
            await withCheckedContinuation { continuation in
                let context = ContactPickContext(productId: productId)
                context.setContinuation(continuation)
                pending.track(routerFacade.productsRouter.showContactPick(context: context))
            }
        }

        guard let picked else { return .dismissed }
        return .picked(account: picked)
    }

    /// The usernames of the contacts the picker would offer, as stored with
    /// each contact when it was added. Only before the first snapshot does it
    /// fetch, blocking the caller, and it does not keep what it read, so a list
    /// with no snapshot behind it cannot go stale.
    func contactUsernames(productId _: ProductId) throws -> HostContactUsernames {
        let snapshot = lock.withLock { usernames }
        let current = try snapshot ?? Self.usernames(of: fetchUnblockedContactsBlocking())
        return .listed(usernames: current)
    }

    func contacts(lookup: HostContactLookup) throws -> HostContactMatches {
        let accountsByHandle = try handleIndex(for: lookup.handleKey)
        return HostContactMatches(accounts: lookup.handles.map { accountsByHandle[$0] })
    }

    private func handleIndex(for handleKey: Data) throws -> [Data: Data] {
        lock.lock()
        if let index = indexes[handleKey] {
            lock.unlock()
            return index
        }
        let snapshot = accounts
        lock.unlock()

        let current = try snapshot ?? fetchUnblockedContactsBlocking().map(\.accountId)
        var accountsByHandle: [Data: Data] = [:]
        for account in current {
            try accountsByHandle[account.blake2b32WithKey(handleKey)] = account
        }

        // A store read before the first snapshot must not become a lasting index.
        lock.withLock {
            if let snapshot, accounts == snapshot {
                if indexes.count >= Self.maxHandleIndexes { indexes.removeAll(keepingCapacity: true) }
                indexes[handleKey] = accountsByHandle
            }
        }
        return accountsByHandle
    }

    private func currentAccounts() async throws -> [Data] {
        let snapshot = lock.withLock { accounts }
        if let snapshot { return snapshot }
        return try await fetchUnblockedContacts().map(\.accountId)
    }

    private func fetchUnblockedContactsBlocking() throws -> [Chat.Contact] {
        let operation = makeFetchOperation()
        operationQueue.addOperations([operation], waitUntilFinished: true)
        return try Self.unblocked(operation.extractNoCancellableResultData())
    }

    private func fetchUnblockedContacts() async throws -> [Chat.Contact] {
        let operation = makeFetchOperation()
        return try await withCheckedThrowingContinuation { continuation in
            operation.completionBlock = {
                continuation.resume(with: Result {
                    try Self.unblocked(operation.extractNoCancellableResultData())
                })
            }
            operationQueue.addOperation(operation)
        }
    }

    private func makeFetchOperation() -> BaseOperation<[Chat.Contact]> {
        repositoryFactory
            .createRepository(forFilter: NSPredicate.isContact())
            .fetchAllOperation(with: RepositoryFetchOptions())
    }

    /// Blocked contacts are dropped here rather than in the predicate, so one
    /// rule decides it and a predicate change cannot quietly offer somebody the
    /// user refused.
    private static func unblocked(_ contacts: [Chat.Contact]) -> [Chat.Contact] {
        contacts.filter { !$0.isBlocked }
    }

    private static func usernames(of contacts: [Chat.Contact]) -> [String] {
        contacts.map(\.username).filter { !$0.isEmpty }
    }
}

/// Hands every snapshot of the host's contact store to `onSnapshot`.
final class ContactsSnapshotObserver {
    private let queue = DispatchQueue(label: "io.parity.truapi.contacts-snapshot")
    private let onSnapshot: ([Chat.Contact]) -> Void
    private let onRemoval: () -> Void
    private var knownAccounts: Set<AccountId>?
    private var subscription: AnyObject?

    init(
        dataProviderFactory: ChatContactDataProviderMaking,
        logger: LoggerProtocol,
        onSnapshot: @escaping ([Chat.Contact]) -> Void,
        onRemoval: @escaping () -> Void
    ) {
        self.onSnapshot = onSnapshot
        self.onRemoval = onRemoval
        subscription = dataProviderFactory.subscribeContactsSnapshot(
            for: NSPredicate.isContact(),
            deliverOn: queue,
            update: { [weak self] contacts in
                self?.receive(contacts)
            },
            failure: { error in
                logger.error("contacts snapshot subscription failed: \(error)")
            }
        )
    }

    private func receive(_ contacts: [Chat.Contact]) {
        onSnapshot(contacts)
        let current = Set(contacts.lazy.filter { !$0.isBlocked }.map(\.accountId))
        defer { knownAccounts = current }
        if let knownAccounts, !knownAccounts.isSubset(of: current) { onRemoval() }
    }
}
