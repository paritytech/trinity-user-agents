import Foundation
import os
import Operation_iOS
import OperationExt
import CoreData
import SubstrateSdk

protocol ChatContactDataProviderMaking {
    func createAllContactsProvider() -> StreamableProvider<Chat.Contact>

    func subscribeContactsSnapshot(
        for predicate: NSPredicate?,
        deliverOn queue: DispatchQueue,
        update: @escaping ([Chat.Contact]) -> Void,
        failure: @escaping (Error) -> Void
    ) -> AnyObject

    func subscribeChatsSnapshot(
        for predicate: NSPredicate?,
        mergesRustRooms: Bool,
        deliverOn queue: DispatchQueue,
        update: @escaping ([Chat.LocalModel]) -> Void,
        failure: @escaping (Error) -> Void
    ) -> AnyObject
}

final class ChatContactDataProviderFactory {
    private let repositoryFactory: ChatContactRepositoryMaking
    private let operationQueue: OperationQueue
    private let logger: LoggerProtocol

    init(
        repositoryFactory: ChatContactRepositoryMaking = ChatContactRepositoryFactory(),
        operationQueue: OperationQueue = OperationManagerFacade.sharedDefaultQueue,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.repositoryFactory = repositoryFactory
        self.operationQueue = operationQueue
        self.logger = logger
    }
}

extension ChatContactDataProviderFactory: ChatContactDataProviderMaking {
    func createAllContactsProvider() -> StreamableProvider<Chat.Contact> {
        let repository = repositoryFactory.createRepository(forFilter: nil)
        let source = EmptyStreamableSource<Chat.Contact>()
        let mapper = ChatContactMapper()

        let observable = CoreDataContextObservable(
            service: repositoryFactory.databaseService,
            mapper: AnyCoreDataMapper(mapper),
            predicate: { _ in true }
        )

        observable.start { [weak self] error in
            if let error {
                self?.logger.error("observable error: \(error)")
            }
        }

        return StreamableProvider(
            source: AnyStreamableSource(source),
            repository: repository,
            observable: AnyDataProviderRepositoryObservable(observable),
            operationManager: OperationManager(operationQueue: operationQueue)
        )
    }

    func subscribeContactsSnapshot(
        for predicate: NSPredicate?,
        deliverOn queue: DispatchQueue,
        update: @escaping ([Chat.Contact]) -> Void,
        failure: @escaping (Error) -> Void
    ) -> AnyObject {
        let request: NSFetchRequest<CDChatContact> = CDChatContact.fetchRequest()
        request.predicate = predicate
        request.sortDescriptors = [
            NSSortDescriptor(
                key: #keyPath(CDChatContact.username),
                ascending: true
            )
        ]

        let mapper = ChatContactMapper()
        let subscriber = CoreDataSnapshotSubscriber<Chat.Contact, CDChatContact>(
            service: repositoryFactory.databaseService,
            mapper: AnyCoreDataMapper(mapper),
            fetchRequest: request,
            callbackQueue: queue,
            logger: logger,
            transform: { $0 },
            onUpdate: update,
            onError: failure
        )

        subscriber.start()
        return subscriber
    }

    func subscribeChatsSnapshot(
        for predicate: NSPredicate?,
        mergesRustRooms: Bool,
        deliverOn queue: DispatchQueue,
        update: @escaping ([Chat.LocalModel]) -> Void,
        failure: @escaping (Error) -> Void
    ) -> AnyObject {
        let request: NSFetchRequest<CDChat> = CDChat.fetchRequest()
        request.predicate = predicate
        request.sortDescriptors = [
            NSSortDescriptor(
                key: #keyPath(CDChat.lastDisplayMessage.order),
                ascending: false
            ),
            NSSortDescriptor(
                key: #keyPath(CDChat.lastDisplayMessage.timestamp),
                ascending: false
            ),
            NSSortDescriptor(
                key: #keyPath(CDChat.contact.chatRequest.timestamp),
                ascending: false
            ),
            NSSortDescriptor(
                key: #keyPath(CDChat.contact.chatRequest.status),
                ascending: true
            ),
            NSSortDescriptor(
                key: #keyPath(CDChat.identifier),
                ascending: true,
                selector: #selector(NSString.localizedCaseInsensitiveCompare)
            )
        ]

        let state = OSAllocatedUnfairLock(initialState: MergedChatsState())
        let mapper = ChatModelMapper()
        let subscriber = CoreDataSnapshotSubscriber<Chat.LocalModel, CDChat>(
            service: repositoryFactory.databaseService,
            mapper: AnyCoreDataMapper(mapper),
            fetchRequest: request,
            callbackQueue: queue,
            logger: logger,
            transform: { chats in
                let sorted = chats.sorted(by: ChatsComparator.lastMessageComparator)
                return mergesRustRooms ? sorted : ChatListRows.apply(to: sorted)
            },
            onUpdate: { chats in
                guard mergesRustRooms else {
                    update(chats)
                    return
                }
                if let rows = state.withLock({ $0.receiveNative(chats) }) { update(rows) }
            },
            onError: failure
        )

        subscriber.start()

        guard mergesRustRooms else {
            return subscriber
        }
        return MergedChatsSubscription(
            coreDataSubscriber: subscriber,
            task: Task {
                let store = try? ProductChatStoreProvider.shared.store()
                var rooms = Self.productSnapshots(store: store).makeAsyncIterator()
                while let (snapshot, models) = try? await rooms.next() {
                    guard !Task.isCancelled else { return }
                    queue.async {
                        if let rows = state.withLock({ $0.receiveRust(snapshot, rooms: models) }) { update(rows) }
                    }
                }
            }
        )
    }
}

struct MergedChatsState {
    private var chats: [Chat.LocalModel]?
    private var rustRooms: [Chat.LocalModel]?
    private var snapshot: ChatStoreSnapshot = .empty

    mutating func receiveNative(_ models: [Chat.LocalModel]) -> [Chat.LocalModel]? {
        chats = models
        return merged()
    }

    mutating func receiveRust(_ ownership: ChatStoreSnapshot, rooms: [Chat.LocalModel]) -> [Chat.LocalModel]? {
        snapshot = ownership
        rustRooms = rooms
        return merged()
    }

    private func merged() -> [Chat.LocalModel]? {
        guard let chats, let rustRooms else { return nil }
        let rustIds = Set(rustRooms.map { $0.chatId.rawRepresentation })
        let kept = chats.filter { chat in
            !snapshot.excludesNativeChat(chat.chatId) && !rustIds.contains(chat.chatId.rawRepresentation)
        }
        return ChatListRows.apply(to: kept + rustRooms)
    }
}

private final class MergedChatsSubscription {
    let coreDataSubscriber: AnyObject
    private let task: Task<Void, Never>

    init(coreDataSubscriber: AnyObject, task: Task<Void, Never>) {
        self.coreDataSubscriber = coreDataSubscriber
        self.task = task
    }

    deinit {
        task.cancel()
    }
}

extension ChatContactDataProviderFactory {
    static func productSnapshots(
        store: (any ProductRoomStoring)?,
        provider: @escaping () -> ChatStoreSnapshot = ChatStoreSnapshot.loadDefault
    ) -> AsyncThrowingStream<(ChatStoreSnapshot, [Chat.LocalModel]), Error> {
        guard let store else {
            return AsyncThrowingStream { continuation in
                continuation.yield((provider(), []))
                continuation.finish()
            }
        }
        return ChatStoreObservation.snapshots(
            revisions: store.revisions,
            fallback: { (provider(), []) },
            read: {
                let snapshot = provider()
                guard snapshot.ready else { throw ProductRoomStoreError.failedToOpen }
                var rooms: [Chat.LocalModel] = []
                for productId in snapshot.productIds.sorted() {
                    rooms += try await store.roomModels(productId: productId)
                }
                return (snapshot, rooms)
            }
        )
    }
}
