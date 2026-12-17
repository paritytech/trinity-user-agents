import Foundation
import AsyncExtensions
import Foundation_iOS
import StructuredConcurrency

extension ChatContactDataProviderMaking {
    func subscribeAllContacts() -> AnyAsyncSequence<[Chat.Contact]> {
        subscribeContactsWithPredicate(nil)
    }

    func subscribeBlockedContacts() -> AnyAsyncSequence<[Chat.Contact]> {
        subscribeContactsWithPredicate(.blockedContacts())
    }

    func subscribeContactsWithPredicate(
        _ predicate: NSPredicate?
    ) -> AnyAsyncSequence<[Chat.Contact]> {
        let syncQueue = DispatchQueue(label: "io.chat.contacts.provider.async.updates")

        return AsyncThrowingStream { continuation in
            let holder = AnyObjectHolder<AnyObject>()

            let provider = subscribeContactsSnapshot(
                for: predicate,
                deliverOn: syncQueue,
                update: { models in
                    continuation.yield(models)
                },
                failure: { error in
                    continuation.yield(with: .failure(error))
                }
            )

            holder.set(provider)

            continuation.onTermination = { @Sendable _ in
                holder.set(nil)
            }
        }
        .eraseToAnyAsyncSequence()
    }

    func subscribeAllChats() -> AnyAsyncSequence<[Chat.LocalModel]> {
        subscribeChatsWithPredicate(nil, mergesRustRooms: true)
    }

    func subscribeChat(by chatId: Chat.Id) -> AnyAsyncSequence<Chat.LocalModel?> {
        let provider = ProductChatStoreProvider.shared
        if
            provider.isRustRoom(chatId),
            let productId = chatId.extensionId,
            let roomId = chatId.roomId {
            return AsyncThrowingStream<Chat.LocalModel?, Error> { continuation in
                let task = Task {
                    do {
                        let store = try provider.store()
                        for try await room in store.roomStream(productId: productId, roomId: roomId) {
                            continuation.yield(room)
                        }
                        continuation.finish()
                    } catch {
                        continuation.finish(throwing: error)
                    }
                }
                continuation.onTermination = { _ in task.cancel() }
            }
            .eraseToAnyAsyncSequence()
        }

        return subscribeChatsWithPredicate(
            .chat(for: chatId.rawRepresentation)
        )
        .map { chats in
            chats.first
        }
        .eraseToAnyAsyncSequence()
    }

    func subscribeActiveIcomingChatRequests() -> AnyAsyncSequence<[Chat.LocalModel]> {
        subscribeChatsWithPredicate(
            .chatWithActiveIncomingRequests()
        )
    }

    func subscribeChatsWithPredicate(
        _ predicate: NSPredicate?,
        mergesRustRooms: Bool = false
    ) -> AnyAsyncSequence<[Chat.LocalModel]> {
        let syncQueue = DispatchQueue(label: "io.chats.provider.async.updates")

        return AsyncThrowingStream { continuation in
            let holder = AnyObjectHolder<AnyObject>()

            let provider = subscribeChatsSnapshot(
                for: predicate,
                mergesRustRooms: mergesRustRooms,
                deliverOn: syncQueue,
                update: { models in
                    continuation.yield(models)
                },
                failure: { error in
                    continuation.yield(with: .failure(error))
                }
            )

            holder.set(provider)

            continuation.onTermination = { @Sendable _ in
                holder.set(nil)
            }
        }
        .eraseToAnyAsyncSequence()
    }
}
