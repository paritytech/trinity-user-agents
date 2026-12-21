import CoreData
import Foundation
import MessageExchangeKit
import Operation_iOS
import SubstrateSdk
import struct TrUAPIHost.ProductId

protocol LeaveChatServicing {
    func leaveChat(_ chat: Chat.LocalModel) async throws
    func leaveRustRoom(productId: String, roomId: String) async throws
}

final class LeaveChatService {
    private let outboxService: ChatOutboxServicing
    private let chatRepository: AnyDataProviderRepository<Chat.LocalModel>
    private let contactRepository: AnyDataProviderRepository<Chat.Contact>
    private let removalCleanupService: ChatRemovalCleanupServicing
    private let callCoordinator: CallCoordinating
    private let databaseService: CoreDataServiceProtocol
    private let roomStoreProvider: ProductChatStoreProvider

    init(
        outboxService: ChatOutboxServicing,
        removalCleanupService: ChatRemovalCleanupServicing,
        callCoordinator: CallCoordinating,
        storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        roomStoreProvider: ProductChatStoreProvider = .shared
    ) {
        self.outboxService = outboxService
        self.removalCleanupService = removalCleanupService
        self.callCoordinator = callCoordinator
        databaseService = storageFacade.databaseService
        self.roomStoreProvider = roomStoreProvider

        chatRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: nil,
                sortDescriptors: [],
                mapper: AnyCoreDataMapper(ChatModelMapper())
            )
        )

        contactRepository = AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: nil,
                sortDescriptors: [],
                mapper: AnyCoreDataMapper(ChatContactMapper())
            )
        )
    }
}

extension LeaveChatService: LeaveChatServicing {
    func leaveRustRoom(productId: String, roomId: String) async throws {
        let store = try roomStoreProvider.store()
        _ = try await store.deleteRoom(productId: productId, roomId: roomId)

        try await removeChatAndUnusedProduct(extensionId: productId, nativeChatId: nil)
    }

    func leaveChat(_ chat: Chat.LocalModel) async throws {
        switch chat.peer {
        case let .person(contact):
            try await leaveChat(chat, with: contact)
        case let .chatExtension(extensionId, _):
            try await removeChatAndUnusedProduct(extensionId: extensionId, nativeChatId: chat.chatId.rawRepresentation)
        }
    }
}

private extension LeaveChatService {
    func leaveChat(_ chat: Chat.LocalModel, with contact: Chat.Contact) async throws {
        await callCoordinator.endCall(withPeer: contact.accountId)

        if !contact.isPeerLeft {
            await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
                outboxService.sendPeerLeftMessage(to: contact) {
                    continuation.resume()
                }
            }
        }

        try await chatRepository.saveOperation({ [] }, { [chat.chatId.rawRepresentation] }).asyncExecute()
        try await contactRepository.saveOperation({ [] }, { [contact.identifier] }).asyncExecute()

        try await removalCleanupService.cleanUpAfterRemoval(of: contact.accountId)
    }

    /// A product learns of the removal from its room list, so nothing is sent. Its last chat takes
    /// the product with it, or the worker would boot again only to recreate the room; opening the
    /// product's app installs it again. Imported Core Data rows are not active chats.
    func removeChatAndUnusedProduct(extensionId: ChatExtension.Id, nativeChatId: String?) async throws {
        let store = (try? ProductId(extensionId)) == nil ? nil : try roomStoreProvider.storeForRemoval()
        let hasRustRooms = try await store?.roomModels(productId: extensionId).isEmpty == false

        try await databaseService.performWrite { context in
            if let nativeChatId, let room: CDChat = try context.first(for: .chat(for: nativeChatId)) {
                context.delete(room)
            }
            guard !hasRustRooms else { return }

            let remainingChats = CDChat.fetchRequest()
            remainingChats.predicate = .chatsForExtension(extensionId)
            let hasNativeChat = try context.fetch(remainingChats).contains { chat in
                guard store != nil, let chatId = chat.chatId else { return true }
                return !self.roomStoreProvider.isRustRoom(chatId)
            }
            guard !hasNativeChat else { return }

            let productMatch = NSPredicate(format: "%K == %@", #keyPath(CDProduct.identifier), extensionId)
            if let product: CDProduct = try context.first(for: productMatch) {
                context.delete(product)
            }
        }
    }
}
