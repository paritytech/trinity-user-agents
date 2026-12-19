import Foundation
import FoundationExt
import os
import TrUAPIHost

private final class RevisionObserver: NativeChatRevisionObserver {
    private let continuation: AsyncThrowingStream<UInt64, Error>.Continuation

    init(_ continuation: AsyncThrowingStream<UInt64, Error>.Continuation) {
        self.continuation = continuation
    }

    func onRevision(revision: UInt64) { continuation.yield(revision) }
    func onComplete() { continuation.finish() }
    func onError(error: ChatStoreError) { continuation.finish(throwing: error) }
}

private final class RefusalObserver: NativeChatRefusalObserver {
    private let continuation: AsyncStream<NativeChatRefusal>.Continuation

    init(_ continuation: AsyncStream<NativeChatRefusal>.Continuation) {
        self.continuation = continuation
    }

    func onRefusal(refusal: NativeChatRefusal) { continuation.yield(refusal) }
}

/// The Rust chat store behind ``ProductRoomStoring``.
///
/// This is the one file that speaks to the generated bindings: it opens the app-group chat file
/// once and maps the records the Rust store answers (`NativeChatRoom`, `NativeChatMessage`) into
/// the chat models the host already draws. Person chats never reach it.
final class RustNativeProductRoomStore: ProductRoomStoring, @unchecked Sendable {
    let handle: NativeChatStore
    private let shuttingDown = OSAllocatedUnfairLock(initialState: false)

    init(handle: NativeChatStore) {
        self.handle = handle
    }

    /// Opens (creating if needed) the dedicated chat database in the shared app group container.
    static func open() throws -> RustNativeProductRoomStore {
        try ChatDatabaseLocation.ensureDatabaseDirectory()
        return try RustNativeProductRoomStore(
            handle: openChatStore(path: ChatDatabaseLocation.databaseURL.path)
        )
    }
}

extension RustNativeProductRoomStore {
    func roomModels(productId: String) async throws -> [Chat.LocalModel] {
        try await handle.listRooms(productId: try ProductId(productId))
            .map { Self.localModel(from: $0) }
    }

    func roomModel(productId: String, roomId: String) async throws -> Chat.LocalModel? {
        try await handle.room(productId: try ProductId(productId), roomId: roomId)
            .map { Self.localModel(from: $0) }
    }

    func messages(
        productId: String,
        roomId: String,
        afterOrder: Int64?,
        limit: Int?
    ) async throws -> [Chat.LocalMessage] {
        let chatId = Chat.Id.chatExtension(productId, roomId: roomId)
        let rows = try await nativeMessages(productId: productId, roomId: roomId, afterOrder: afterOrder, limit: limit)
        return Self.localMessages(from: rows, chatId: chatId, productId: productId)
    }

    /// The edit history sheet lists the current text at its edit time, then the one kept revision. A revision an
    /// earlier edit wrote carries that edit's time; only the original text carries the send time. The feed keeps
    /// the send time on the message itself.
    func editHistory(productId: String, roomId: String, messageId: String) async throws -> [Chat.LocalMessage] {
        let rows = try await nativeMessages(productId: productId, roomId: roomId, afterOrder: nil, limit: nil)
        guard let native = rows.first(where: { $0.messageId == messageId }) else { return [] }
        let chatId = Chat.Id.chatExtension(productId, roomId: roomId)
        return Self.localMessages(from: [native], chatId: chatId, productId: productId).reversed().map { version in
            guard version.messageId == messageId, let savedAt = native.revision?.editedAt else { return version }
            return Chat.LocalMessage(
                messageId: version.messageId,
                chatId: version.chatId,
                origin: version.origin,
                creationSource: version.creationSource,
                status: version.status,
                timestamp: savedAt,
                content: version.content,
                reactions: version.reactions,
                compactionId: version.compactionId,
                relatedMessages: version.relatedMessages,
                order: version.order
            )
        }
    }

    private func nativeMessages(
        productId: String,
        roomId: String,
        afterOrder: Int64?,
        limit: Int?
    ) async throws -> [NativeChatMessage] {
        let product = try ProductId(productId)
        var rows: [NativeChatMessage] = []
        var cursor = afterOrder
        let pageSize = limit.map { UInt32(clamping: $0) }
        while true {
            let page = try await handle.messages(
                productId: product,
                roomId: roomId,
                afterOrder: cursor,
                limit: limit == nil ? 500 : pageSize
            )
            rows += page
            guard limit == nil, page.count == 500, let last = page.last?.order, last != cursor else {
                break
            }
            cursor = last
        }
        return rows
    }

    func placeRoom(productId: String, roomId: String, name: String) async throws -> Bool {
        try await handle.placeRoom(productId: try ProductId(productId), roomId: roomId, name: name)
    }

    func appendUserMessage(
        productId: String,
        roomId: String,
        messageId: String?,
        content: Chat.LocalMessage.Content,
        replyTo: String?,
        timestamp: UInt64?
    ) async throws -> ProductRoomSentMessage {
        var contentReplyTarget: String?
        let body = try ChatMessageBody.userBody(for: content, replyTo: &contentReplyTarget)
        var replyTarget = replyTo ?? contentReplyTarget
        if replyTo == nil, let visibleTarget = contentReplyTarget {
            // The store addresses a reply by its stored id; the visible id names the same message.
            let storedRows = try await allNativeMessages(productId: productId, roomId: roomId)
            guard let stored = storedRows.first(where: { $0.messageId == visibleTarget }) else {
                throw ProductRoomStoreError.unknownMessage
            }
            replyTarget = stored.storedId
        }
        let sent: NativeChatSentMessage
        do {
            sent = try await handle.appendUserMessage(
                productId: try ProductId(productId),
                roomId: roomId,
                messageId: messageId,
                body: body,
                replyTo: replyTarget,
                timestamp: timestamp
            )
        } catch ChatStoreError.UnknownRoom {
            throw ProductRoomStoreError.unknownRoom(roomId)
        } catch ChatStoreError.UnknownMessage {
            throw ProductRoomStoreError.unknownMessage
        }
        let message = Self.localMessage(
            from: sent.message,
            chatId: .chatExtension(productId, roomId: roomId),
            productId: productId
        )
        return ProductRoomSentMessage(message: message, hostPostsToProduct: sent.route == .messagePosted)
    }

    func editUserMessage(
        productId: String,
        roomId: String,
        messageId: String,
        newText: String
    ) async throws -> Chat.LocalMessage {
        do {
            let stored = try await handle.editUserMessage(
                productId: try ProductId(productId),
                roomId: roomId,
                messageId: messageId,
                text: newText,
                editedAt: Date().toChatTimestamp()
            )
            return Self.localMessage(
                from: stored,
                chatId: .chatExtension(productId, roomId: roomId),
                productId: productId
            )
        } catch ChatStoreError.UnknownRoom {
            throw ProductRoomStoreError.unknownRoom(roomId)
        } catch ChatStoreError.UnknownMessage {
            throw ProductRoomStoreError.unknownMessage
        }
    }

    func placeUserReaction(productId: String, roomId: String, messageId: String, emoji: String) async throws {
        do {
            try await handle.placeUserReaction(
                productId: try ProductId(productId),
                roomId: roomId,
                messageId: messageId,
                emoji: emoji
            )
        } catch ChatStoreError.UnknownRoom {
            throw ProductRoomStoreError.unknownRoom(roomId)
        } catch ChatStoreError.UnknownMessage {
            throw ProductRoomStoreError.unknownMessage
        }
    }

    func removeUserReaction(productId: String, roomId: String, messageId: String, emoji: String) async throws {
        do {
            try await handle.removeUserReaction(
                productId: try ProductId(productId),
                roomId: roomId,
                messageId: messageId,
                emoji: emoji
            )
        } catch ChatStoreError.UnknownRoom {
            throw ProductRoomStoreError.unknownRoom(roomId)
        } catch ChatStoreError.UnknownMessage {
            throw ProductRoomStoreError.unknownMessage
        }
    }

    func markMessagesSeen(
        productId: String,
        roomId: String,
        messageIds: [String],
        reactionMessageIds: [String]
    ) async throws {
        guard !messageIds.isEmpty || !reactionMessageIds.isEmpty else { return }
        do {
            _ = try await handle.markMessagesSeen(
                productId: try ProductId(productId),
                roomId: roomId,
                messageIds: messageIds,
                reactionMessageIds: reactionMessageIds
            )
        } catch ChatStoreError.UnknownRoom {
            throw ProductRoomStoreError.unknownRoom(roomId)
        }
    }

    func searchMessages(productId: String, query: String, limit: Int) async throws -> [Chat.LocalMessage] {
        let messages = try await handle.searchMessages(
            productId: try ProductId(productId),
            query: query,
            limit: UInt32(clamping: limit)
        )
        return messages.map { message in
            Self.localMessage(
                from: message,
                chatId: .chatExtension(productId, roomId: message.roomId),
                productId: productId
            )
        }
    }

    func revisions() -> AsyncThrowingStream<UInt64, Error> {
        AsyncThrowingStream(bufferingPolicy: .bufferingNewest(1)) { continuation in
            do {
                let subscription = try shuttingDown.withLock { closing in
                    guard !closing else { throw ProductRoomStoreError.shuttingDown }
                    return try handle.observeRevisions(observer: RevisionObserver(continuation))
                }
                continuation.onTermination = { _ in subscription.cancel() }
            } catch {
                continuation.finish(throwing: error)
            }
        }
    }

    func refusals(productId: String, roomId: String) -> AsyncStream<NativeChatRefusal> {
        AsyncStream { continuation in
            do {
                let subscription = try shuttingDown.withLock { closing in
                    guard !closing else { throw ProductRoomStoreError.shuttingDown }
                    return try handle.observeRefusals(
                        productId: try ProductId(productId),
                        roomId: roomId,
                        observer: RefusalObserver(continuation)
                    )
                }
                continuation.onTermination = { _ in subscription.cancel() }
            } catch {
                continuation.finish()
            }
        }
    }

    func openProductKeptRoom(productId: String, roomId: String) async throws -> ProductKeptRoom? {
        let room = try await handle.room(productId: try ProductId(productId), roomId: roomId)
        guard room?.config.productSource == true else { return nil }
        do {
            return try await ProductKeptRoom.open(
                ref: ProductRoomRef(productId: productId, roomId: roomId),
                store: handle
            )
        } catch ChatStoreError.HostStoredRoom {
            // The product moved the messages to the host since the read above.
            return nil
        }
    }

    func badgeContribution(excludingRoomIdentifiers: Set<String>) async throws -> Int {
        let projection = try await handle.badgeProjection()
        return projection.rooms.reduce(0) { sum, room in
            let identifier = Chat.Id.chatExtension(room.productId.rawValue, roomId: room.roomId).rawRepresentation
            return excludingRoomIdentifiers.contains(identifier) ? sum : sum + Int(room.contribution)
        }
    }

    func deleteRoom(productId: String, roomId: String) async throws -> Bool {
        try await handle.deleteRoom(productId: try ProductId(productId), roomId: roomId)
    }

    func closeForReset() async throws {
        shuttingDown.withLock { $0 = true }
        do {
            try await handle.closeDatabase()
        } catch {
            throw ProductRoomStoreError.failedToClose
        }
    }
}

extension RustNativeProductRoomStore {
    func allNativeMessages(productId: String, roomId: String) async throws -> [NativeChatMessage] {
        let product = try ProductId(productId)
        var rows: [NativeChatMessage] = []
        var cursor: Int64?
        while true {
            let page = try await handle.messages(
                productId: product,
                roomId: roomId,
                afterOrder: cursor,
                limit: 500
            )
            rows += page
            guard page.count == 500, let last = page.last?.order, last != cursor else { break }
            cursor = last
        }
        return rows
    }
}

extension RustNativeProductRoomStore {
    static func localModel(from room: NativeChatRoom) -> Chat.LocalModel {
        let productId = room.productId.rawValue
        let chatId = Chat.Id.chatExtension(productId, roomId: room.roomId)
        let iconText = chatRoomIconText(icon: room.icon)
        return Chat.LocalModel(
            peer: .chatExtension(productId, roomId: room.roomId),
            message: room.lastMessage.map {
                $0.previewMessage(productId: productId).localMessage(chatId: chatId)
            },
            unreadDisplayMessageCount: Int(room.unseenCount),
            hasIncomingReaction: room.unseenReaction,
            createdAt: Date.fromChatTimestamp(room.createdAt),
            roomMetadata: Chat.RoomMetadata(
                chatRelativeId: room.roomId,
                name: room.name,
                icon: iconText.isEmpty ? nil : iconText,
                description: room.description,
                placeholder: room.placeholder
            ),
            peerSeenOrder: UInt64(max(0, room.peerReadOrder ?? 0)),
            roomFooter: Chat.RoomFooter(room.footer),
            roomDeclarations: Chat.RoomDeclarations(
                config: room.storedConfig,
                configGeneration: Int64(room.configGeneration),
                storedPreview: room.storedPreview,
                placeholder: room.placeholder
            )
        )
    }

    static func localMessage(
        from native: NativeChatMessage,
        chatId: Chat.Id,
        productId: String
    ) -> Chat.LocalMessage {
        let isUser = native.author == .user
        let origin: Chat.LocalMessage.Origin = isUser
            ? .user
            : .chatExtension(productId)
        let status: Chat.LocalMessage.Status = isUser
            ? .outgoing(native.status.outgoingStatus)
            : .incoming(native.unread ? .new : .seen)

        return Chat.LocalMessage(
            messageId: native.messageId,
            chatId: chatId,
            origin: origin,
            creationSource: .localDevice,
            status: status,
            timestamp: native.timestamp,
            content: native.body.nativeContent(replyTo: native.replyToMessageId),
            reactions: reactions(from: native, chatId: chatId, productId: productId),
            compactionId: nil,
            relatedMessages: [],
            order: UInt64(max(0, native.order))
        )
    }

    static func localMessages(
        from rows: [NativeChatMessage],
        chatId: Chat.Id,
        productId: String
    ) -> [Chat.LocalMessage] {
        var result: [Chat.LocalMessage] = []
        result.reserveCapacity(rows.count)
        for native in rows {
            let message = localMessage(from: native, chatId: chatId, productId: productId)
            if native.editedAt != nil, let currentText = native.body.plainText {
                // The base message keeps the earlier body; the latest edit is a marker row the
                // existing chat view uses both to draw the current text and to show the history.
                let previous: Chat.LocalMessage
                if let revision = native.revision, revision.body.plainText != nil {
                    previous = Chat.LocalMessage(
                        messageId: message.messageId,
                        chatId: chatId,
                        origin: message.origin,
                        creationSource: .localDevice,
                        status: message.status,
                        timestamp: native.timestamp,
                        content: revision.body.nativeContent(replyTo: native.replyToMessageId),
                        reactions: message.reactions,
                        compactionId: nil,
                        relatedMessages: [],
                        order: message.order
                    )
                } else {
                    previous = message
                }
                result.append(previous)

                let edit = Chat.LocalMessage(
                    messageId: native.messageId + "/edit",
                    chatId: chatId,
                    origin: message.origin,
                    creationSource: .localDevice,
                    status: .incoming(.seen),
                    timestamp: native.editedAt ?? native.timestamp,
                    content: .edited(.init(
                        messageId: native.messageId,
                        newContent: .init(text: currentText, attachments: nil)
                    )),
                    reactions: [],
                    compactionId: nil,
                    relatedMessages: [],
                    order: message.order
                )
                result.append(edit)
            } else {
                result.append(message)
            }
        }
        return result
    }

    static func reactions(
        from native: NativeChatMessage,
        chatId: Chat.Id,
        productId: String
    ) -> [Chat.MessageReaction] {
        native.reactions.flatMap { summary in
            let visibleId = native.messageId
            let otherCount = summary.reactedByUser ? max(0, Int(summary.count) - 1) : Int(summary.count)
            var rows: [Chat.MessageReaction] = []
            if summary.reactedByUser {
                rows.append(Chat.MessageReaction(
                    messageId: visibleId,
                    emoji: summary.emoji,
                    origin: .user,
                    chatId: chatId,
                    timestamp: native.timestamp
                ))
            }
            rows.append(contentsOf: (0..<otherCount).map { _ in
                Chat.MessageReaction(
                    messageId: visibleId,
                    emoji: summary.emoji,
                    origin: .chatExtension(productId),
                    chatId: chatId,
                    timestamp: native.timestamp
                )
            })
            return rows
        }
    }
}
