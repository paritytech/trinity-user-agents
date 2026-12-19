import AsyncExtensions
import Foundation
import TrUAPIHost

/// The parts of the engine for a room whose product keeps its messages: the core holds the window the screen shows
/// and applies what the user does in it.
extension ChatEngine {
    func toggleProductKeptReaction(messageId: Chat.MessageId, emoji: String) async -> Bool {
        guard let context = productKeptScreen.actionContext() else {
            return false
        }
        let outcome = await context.room.toggleReaction(messageId: messageId, emoji: emoji)
        productKeptScreen.report(outcome, of: .reaction, in: context)
        return true
    }

    func deleteProductKeptMessage(messageId: Chat.MessageId) async {
        guard let context = productKeptScreen.actionContext() else {
            return
        }
        let outcome = await context.room.delete(messageId: messageId)
        productKeptScreen.report(outcome, of: .delete, in: context)
    }

    func loadOlderMessages() async {
        await productKeptScreen.room?.loadOlder()
    }

    func loadNewerMessages() async {
        await productKeptScreen.room?.loadNewer()
    }

    func jump(to messageId: Chat.MessageId) async -> Bool {
        await productKeptScreen.room?.jump(to: messageId) ?? false
    }

    /// The feed of a product room while the screen iterates: the window the core holds while the room's product
    /// keeps its messages, and what the host stores otherwise. A room that moves its messages either way changes
    /// source at once: the core closes the window of a room whose messages move to the host, and the room opens its
    /// window again once its product keeps them.
    func productRoomFeed(
        ref: ProductRoomRef,
        opened: ProductKeptRoom?,
        store: any ProductRoomStoring
    ) -> AnyAsyncSequence<ChatFeed> {
        let screen = productKeptScreen
        let feed = AsyncThrowingStream<ChatFeed, Error>(bufferingPolicy: .bufferingNewest(1)) { continuation in
            let task = Task {
                var room = opened
                do {
                    while !Task.isCancelled {
                        if let shown = room {
                            for await window in shown.windows {
                                // An empty window waiting for its first page shows nothing yet, so the screen opens
                                // at the first unread message of that page.
                                if case .loading = window.readiness, window.messages.isEmpty {
                                    continue
                                }
                                continuation.yield(shown.feed(of: window))
                            }
                            let followSource = shown.canFollowSource
                            screen.hide(shown)
                            guard !Task.isCancelled, followSource else { break }
                        }
                        let productKeeps = try await Self.showStoredMessages(of: ref, store: store, into: continuation)
                        guard productKeeps else { break }
                        let reservation = screen.reserve()
                        room = try await store.openProductKeptRoom(productId: ref.productId, roomId: ref.roomId)
                        if let reopened = room, !screen.show(reopened, reservation: reservation) { break }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
        return feed.eraseToAnyAsyncSequence()
    }

    /// Shows what the host stores of the room until its product keeps its messages. False when the stored messages
    /// end first.
    private static func showStoredMessages(
        of ref: ProductRoomRef,
        store: any ProductRoomStoring,
        into continuation: AsyncThrowingStream<ChatFeed, Error>.Continuation
    ) async throws -> Bool {
        enum StoredEnd { case messagesEnded, productKeepsMessages, sourceUnknown }

        return try await withThrowingTaskGroup(of: StoredEnd.self) { group in
            group.addTask {
                for try await messages in store.roomMessagesStream(productId: ref.productId, roomId: ref.roomId) {
                    continuation.yield(.complete(messages))
                }
                return .messagesEnded
            }
            group.addTask {
                let sources = ChatStoreObservation.snapshots(
                    revisions: { store.revisions() },
                    read: { try await store.keepsMessagesInProduct(productId: ref.productId, roomId: ref.roomId) }
                )
                // A room whose source the store cannot read keeps showing what the host stores.
                do {
                    for try await productKeeps in sources where productKeeps {
                        return .productKeepsMessages
                    }
                } catch {}
                return .sourceUnknown
            }
            while let end = try await group.next() {
                if case .sourceUnknown = end { continue }
                group.cancelAll()
                return end == .productKeepsMessages
            }
            return false
        }
    }

    func sendUserMessage(_ content: Chat.LocalMessage.Content, in context: ProductKeptActionContext) async throws {
        let room = context.room
        switch content {
        case let .text(text):
            productKeptScreen.report(await room.send(text: text, replyTo: nil), of: .message, in: context)
        case let .reply(reply):
            guard let text = reply.ownContent.text else {
                throw ProductRoomStoreError.unsupportedUserContent
            }
            let outcome = await room.send(text: text, replyTo: reply.messageId)
            try productKeptScreen.reportReply(outcome, in: context)
        case let .edited(edit):
            guard let text = edit.newContent.text else {
                throw ProductRoomStoreError.unsupportedUserContent
            }
            productKeptScreen.report(await room.edit(messageId: edit.messageId, text: text), of: .edit, in: context)
        default:
            // A reaction goes through `toggleProductKeptReaction`, and these rooms take no media yet.
            throw ProductRoomStoreError.unsupportedUserContent
        }
    }
}

extension NativeChatRefusedAction {
    /// What the user did that the product refused, for a refusal without a reason.
    var notice: String {
        switch self {
        case .message: String(localized: .ChatExtension.refusedMessage)
        case .edit: String(localized: .ChatExtension.refusedEdit)
        case .reaction: String(localized: .ChatExtension.refusedReaction)
        case .delete: String(localized: .ChatExtension.refusedDelete)
        }
    }
}
