import Foundation
import TrUAPIHost

#if canImport(AsyncExtensions)
    import AsyncExtensions
#endif

/// A product room the Rust chat store owns, named by its product and room id.
struct ProductRoomRef: Hashable, Sendable {
    let productId: String
    let roomId: String

    var chatId: Chat.Id {
        .chatExtension(productId, roomId: roomId)
    }
}

/// A message of the user the store kept, and who tells the product of it.
struct ProductRoomSentMessage: Sendable {
    let message: Chat.LocalMessage
    /// `true`: the host sends the message to the product as a `MessagePosted` action. `false`: the room
    /// registered for user actions, so the core sends it and the host sends nothing.
    let hostPostsToProduct: Bool
}

extension ChatFailedSend {
    /// What the user can do with a message the outbox says failed. Nil for a message on its way: the core sends it
    /// again by itself.
    init?(_ row: NativeChatMessage) {
        guard row.author == .user, row.status == .failed,
              case let .failed(failure, retryable) = row.outbox else { return nil }
        if case .stale = failure, case .text = row.body {
            self.init(canRetry: false, canSendAgain: true)
        } else {
            self.init(canRetry: retryable, canSendAgain: false)
        }
    }

    /// The failed messages of the user among `rows`, by message id.
    static func byMessage(in rows: [NativeChatMessage]) -> [Chat.MessageId: ChatFailedSend] {
        var failed: [Chat.MessageId: ChatFailedSend] = [:]
        for row in rows {
            if let failedSend = ChatFailedSend(row) {
                failed[row.messageId] = failedSend
            }
        }
        return failed
    }
}

/// The Rust-owned product-room store, in the chat models the host already draws.
///
/// One handle serves every product room: the app opens the file once and native readers and writers
/// share it. Person chats, roomless product chats and legacy product rooms whose import failed stay
/// in Core Data. Product writes that only the core can make (create with configuration, metadata,
/// preview, footer, delete, product posts, feed updates) reach the store from the core's platform
/// side, not through this surface.
protocol ProductRoomStoring: Sendable {
    /// Every room of one product, as chat models, ordered by room id.
    func roomModels(productId: String) async throws -> [Chat.LocalModel]

    /// One room of one product, or nil when the store holds no such room.
    func roomModel(productId: String, roomId: String) async throws -> Chat.LocalModel?

    /// The messages of one room in display order, optionally after one stored order.
    func messages(
        productId: String,
        roomId: String,
        afterOrder: Int64?,
        limit: Int?
    ) async throws -> [Chat.LocalMessage]

    /// What the screen shows of a room whose messages the host stores: every message, and the messages of the user
    /// that cannot reach the product.
    func feed(productId: String, roomId: String) async throws -> ChatFeed

    /// Sends a message of the user that failed again under its id, when its failure allows it. Answers whether it
    /// goes again.
    func retryOutboxMessage(productId: String, roomId: String, messageId: String) async throws -> Bool

    func resendStaleText(productId: String, roomId: String, messageId: String) async throws -> Bool

    /// Drops a message of the user that failed. Answers whether it was dropped.
    func discardOutboxMessage(productId: String, roomId: String, messageId: String) async throws -> Bool

    /// The versions of one message the edit history sheet lists, newest first, each at the time it was saved.
    func editHistory(productId: String, roomId: String, messageId: String) async throws -> [Chat.LocalMessage]

    /// Inserts a room the host places itself, when absent. Answers whether it inserted.
    func placeRoom(productId: String, roomId: String, name: String) async throws -> Bool

    /// Stores a message the user wrote in a room, and says who tells the product of it.
    func appendUserMessage(
        productId: String,
        roomId: String,
        messageId: String?,
        content: Chat.LocalMessage.Content,
        replyTo: String?,
        timestamp: UInt64?
    ) async throws -> ProductRoomSentMessage

    /// Edits a text message the user wrote in a room.
    func editUserMessage(
        productId: String,
        roomId: String,
        messageId: String,
        newText: String
    ) async throws -> Chat.LocalMessage

    /// Places the user's reaction on a message of a room.
    func placeUserReaction(productId: String, roomId: String, messageId: String, emoji: String) async throws

    /// Removes the user's reaction from a message of a room.
    func removeUserReaction(productId: String, roomId: String, messageId: String, emoji: String) async throws

    /// Marks only the indicated messages and reactions seen, by product-visible id.
    func markMessagesSeen(
        productId: String,
        roomId: String,
        messageIds: [String],
        reactionMessageIds: [String]
    ) async throws

    /// Messages of one product whose text contains the query, newest first.
    func searchMessages(productId: String, query: String, limit: Int) async throws -> [Chat.LocalMessage]

    func revisions() -> AsyncThrowingStream<UInt64, Error>

    /// Each refusal of the product of one room from now on, while the caller keeps iterating. Its reason can
    /// quote what the user wrote: show it, never log it.
    func refusals(productId: String, roomId: String) -> AsyncStream<NativeChatRefusal>

    /// Opens the window of a room whose product keeps its messages, or answers nil for a room whose messages the
    /// host stores. The store holds none of the window's messages.
    func openProductKeptRoom(productId: String, roomId: String) async throws -> ProductKeptRoom?

    /// Whether the product of the room keeps its messages, as the room's configuration says now.
    func keepsMessagesInProduct(productId: String, roomId: String) async throws -> Bool

    /// What the store's rooms add to the app badge, excluding rooms the caller already counts.
    func badgeContribution(excludingRoomIdentifiers: Set<String>) async throws -> Int

    /// Deletes one room with its messages and declarations.
    func deleteRoom(productId: String, roomId: String) async throws -> Bool

    /// Checkpoints and closes the database so its files can be removed for a reset.
    func closeForReset() async throws
}

extension ProductRoomStoring {
    func message(productId: String, roomId: String, messageId: String) async throws -> Chat.LocalMessage? {
        try await messages(productId: productId, roomId: roomId, afterOrder: nil, limit: nil)
            .first { $0.messageId == messageId }
    }
}

enum ProductRoomStoreError: Error, Equatable {
    case unknownRoom(String)
    case unknownMessage
    /// The store refused a message or an edit of the user before it kept anything.
    case notSent
    /// The product did not take a message or an edit of the user, or never received it. A refusal notice already
    /// said so.
    case refused
    /// The host cannot tell whether the product took a message or an edit of the user. Nothing sends it again.
    case outcomeUnknown
    /// The operation belongs to the Rust store's platform side.
    case rustOwnedOperationUnsupported
    case unsupportedUserContent
    case failedToOpen
    case failedToClose
    case shuttingDown
    case importFailed(String)
}

extension ProductRoomStoreError {
    /// Whether nothing of a message or edit of the user was kept: there was no open store, the store refused the
    /// write before it began, or the product refused it. Other failures can follow a commit.
    var keptNothingOfUserWrite: Bool {
        switch self {
        case .notSent,
             .unknownRoom,
             .failedToOpen,
             .shuttingDown,
             .refused:
            true
        default:
            false
        }
    }
}

#if canImport(AsyncExtensions)
    enum ChatStoreObservation {
        typealias Revisions = () -> AsyncThrowingStream<UInt64, Error>

        static func snapshots<Value>(
            revisions: @escaping Revisions,
            fallback: (() -> Value)? = nil,
            read: @escaping () async throws -> Value
        ) -> AsyncThrowingStream<Value, Error> {
            AsyncThrowingStream(bufferingPolicy: .bufferingNewest(1)) { continuation in
                let task = Task {
                    var failures = 0
                    var initial = true
                    defer { continuation.finish() }
                    while !Task.isCancelled {
                        do {
                            for try await _ in revisions() {
                                let value = try await read()
                                guard !Task.isCancelled else { return }
                                continuation.yield(value)
                                initial = false
                                failures = 0
                            }
                            break
                        } catch is CancellationError {
                            return
                        } catch ProductRoomStoreError.shuttingDown {
                            return
                        } catch {
                            guard !Task.isCancelled else { return }
                            guard failures < 3 else {
                                if fallback == nil { continuation.finish(throwing: error) }
                                break
                            }
                            try? await Task.sleep(for: .milliseconds(100 << failures))
                            failures += 1
                        }
                    }
                    if initial, !Task.isCancelled, let fallback { continuation.yield(fallback()) }
                }
                continuation.onTermination = { _ in task.cancel() }
            }
        }
    }

    extension ChatStoreSnapshot {
        func excludesNativeChat(_ id: Chat.Id) -> Bool {
            guard ready else { return ProductChatStoreProvider.shared.isRustRoom(id) }
            return rustOwnedRoomIdentifiers.contains(id.rawRepresentation) ||
                rustBadgeContributions[id.rawRepresentation] != nil
        }
    }

    extension ProductRoomStoring {
        /// The rooms of one product, re-read whenever the store's revision moves.
        func roomListStream(productId: String) -> AnyAsyncSequence<[Chat.LocalModel]> {
            ChatStoreObservation.snapshots(revisions: revisions) { [self] in
                try await roomModels(productId: productId)
            }
            .eraseToAnyAsyncSequence()
        }

        /// One room, re-read whenever the store's revision moves.
        func roomStream(productId: String, roomId: String) -> AnyAsyncSequence<Chat.LocalModel?> {
            ChatStoreObservation.snapshots(revisions: revisions) { [self] in
                try await roomModel(productId: productId, roomId: roomId)
            }
            .eraseToAnyAsyncSequence()
        }

        /// The messages of one room, re-read whenever the store's revision moves.
        func roomMessagesStream(productId: String, roomId: String) -> AnyAsyncSequence<[Chat.LocalMessage]> {
            ChatStoreObservation.snapshots(revisions: revisions) { [self] in
                try await messages(productId: productId, roomId: roomId, afterOrder: nil, limit: nil)
            }
            .eraseToAnyAsyncSequence()
        }

        /// What the screen shows of a room whose messages the host stores, re-read whenever the store's revision
        /// moves.
        func roomFeedStream(productId: String, roomId: String) -> AnyAsyncSequence<ChatFeed> {
            ChatStoreObservation.snapshots(revisions: revisions) { [self] in
                try await feed(productId: productId, roomId: roomId)
            }
            .eraseToAnyAsyncSequence()
        }
    }
#endif
