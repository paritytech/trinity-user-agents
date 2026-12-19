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

    func loadOlderMessages() async {
        await productKeptScreen.room?.loadOlder()
    }

    func loadNewerMessages() async {
        await productKeptScreen.room?.loadNewer()
    }

    func jump(to messageId: Chat.MessageId) async -> Bool {
        await productKeptScreen.room?.jump(to: messageId) ?? false
    }

    /// The windows of a room whose product keeps its messages, while the screen iterates. A room that stops keeping
    /// its messages in the product closes its window, and the feed goes on with what the host stores.
    func productKeptFeed(from room: ProductKeptRoom, store: any ProductRoomStoring) -> AnyAsyncSequence<ChatFeed> {
        let screen = productKeptScreen
        let feed = AsyncThrowingStream<ChatFeed, Error>(bufferingPolicy: .bufferingNewest(1)) { continuation in
            let task = Task {
                for await window in room.windows {
                    // An empty window waiting for its first page shows nothing yet, so the screen opens at the
                    // first unread message of that page.
                    if case .loading = window.readiness, window.messages.isEmpty {
                        continue
                    }
                    continuation.yield(room.feed(of: window))
                }
                screen.hide(room)
                guard !Task.isCancelled, !room.isClosedHere else {
                    continuation.finish()
                    return
                }
                do {
                    let stored = store.roomMessagesStream(productId: room.ref.productId, roomId: room.ref.roomId)
                    for try await messages in stored {
                        continuation.yield(.complete(messages))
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
            productKeptScreen.report(outcome, of: .message, in: context)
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
        }
    }
}
