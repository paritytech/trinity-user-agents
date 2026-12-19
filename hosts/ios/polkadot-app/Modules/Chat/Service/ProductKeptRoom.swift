import Foundation
import os
import TrUAPIHost

/// Hands the windows of an open product room to one stream. The core delivers only the latest window after a
/// burst, so the stream keeps only the latest too.
private final class ProductKeptRoomObserver: NativeProductRoomObserver {
    private let continuation: AsyncStream<NativeProductRoomWindow>.Continuation

    init(_ continuation: AsyncStream<NativeProductRoomWindow>.Continuation) {
        self.continuation = continuation
    }

    func onWindow(window: NativeProductRoomWindow) { continuation.yield(window) }
    func onClosed() { continuation.finish() }
}

/// The open window of a room whose product keeps its messages. The core holds the window, pages it and applies what
/// the user does in it; this class shows the window in the chat models and passes the user's actions on.
///
/// Close it when the screen stops showing the room: the core then keeps the newest page for the next open and
/// releases the product's Worker.
final class ProductKeptRoom: @unchecked Sendable {
    let ref: ProductRoomRef
    /// The windows of the room, until it closes or stops keeping its messages in the product.
    let windows: AsyncStream<NativeProductRoomWindow>
    private let continuation: AsyncStream<NativeProductRoomWindow>.Continuation
    private let handle: NativeProductRoom
    private let shown = OSAllocatedUnfairLock<[Chat.LocalMessage]>(initialState: [])
    private let closedHere = OSAllocatedUnfairLock(initialState: false)

    /// A room over an open handle. The observer the handle reports to yields to `continuation`.
    init(
        ref: ProductRoomRef,
        handle: NativeProductRoom,
        windows: AsyncStream<NativeProductRoomWindow>,
        continuation: AsyncStream<NativeProductRoomWindow>.Continuation
    ) {
        self.ref = ref
        self.handle = handle
        self.windows = windows
        self.continuation = continuation
    }

    static func open(ref: ProductRoomRef, store: NativeChatStore) async throws -> ProductKeptRoom {
        let (windows, continuation) = AsyncStream.makeStream(
            of: NativeProductRoomWindow.self,
            bufferingPolicy: .bufferingNewest(1)
        )
        let handle = try await store.openProductRoom(
            productId: try ProductId(ref.productId),
            roomId: ref.roomId,
            observer: ProductKeptRoomObserver(continuation)
        )
        return ProductKeptRoom(ref: ref, handle: handle, windows: windows, continuation: continuation)
    }

    deinit {
        close()
    }
}

extension ProductKeptRoom {
    /// What the screen shows of `window`. The room keeps the messages for ``message(withId:)``.
    func feed(of window: NativeProductRoomWindow) -> ChatFeed {
        let feed = ChatFeed(window: window, ref: ref)
        shown.withLock { $0 = feed.messages }
        return feed
    }

    /// A message the screen shows now.
    func message(withId messageId: Chat.MessageId) -> Chat.LocalMessage? {
        shown.withLock { messages in messages.first { $0.messageId == messageId } }
    }

    /// A page that failed a moment ago answers `busy`: the room asks it once more after the pause the core keeps
    /// between failed pages, so the screen's request is not lost.
    func loadOlder() async {
        if case .busy = await handle.loadOlder() {
            try? await Task.sleep(for: Self.failedPagePause)
            _ = await handle.loadOlder()
        }
    }

    func loadNewer() async {
        if case .busy = await handle.loadNewer() {
            try? await Task.sleep(for: Self.failedPagePause)
            _ = await handle.loadNewer()
        }
    }

    /// Pages until the window holds the message. False when the room has no such message.
    func jump(to messageId: Chat.MessageId) async -> Bool {
        await handle.jumpTo(messageId: messageId)
    }

    func send(text: String, replyTo: Chat.MessageId?) async -> NativeProductRoomActionOutcome {
        await handle.sendText(text: text, replyTo: replyTo)
    }

    func edit(messageId: Chat.MessageId, text: String) async -> NativeProductRoomActionOutcome {
        await handle.edit(messageId: messageId, text: text)
    }

    /// Deletes a message of the user. The window removes it once the product took the delete.
    func delete(messageId: Chat.MessageId) async -> NativeProductRoomActionOutcome {
        await handle.delete(messageId: messageId)
    }

    /// Places the user's reaction, replacing their other one, or removes it when the user has it.
    func toggleReaction(messageId: Chat.MessageId, emoji: String) async -> NativeProductRoomActionOutcome {
        await handle.toggleReaction(messageId: messageId, emoji: emoji)
    }

    /// The user saw these messages. The core tells the product of the newest one when that is news.
    func markSeen(_ messageIds: [Chat.MessageId]) {
        handle.markSeen(messageIds: messageIds)
    }

    /// True when this app closed the room, rather than the core because the room stopped keeping its messages in
    /// the product.
    var isClosedHere: Bool {
        closedHere.withLock { $0 }
    }

    var canFollowSource: Bool {
        !isClosedHere && !handle.ownerChanged()
    }

    func close() {
        closedHere.withLock { $0 = true }
        continuation.finish()
        handle.closeRoom()
    }

    private static let failedPagePause = Duration.seconds(1)
}

extension RustNativeProductRoomStore {
    func openProductKeptRoom(productId: String, roomId: String) async throws -> ProductKeptRoom? {
        guard try await keepsMessagesInProduct(productId: productId, roomId: roomId) else { return nil }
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

    /// Reads the room's configuration, trying a busy database again as the message streams do, so a room the host
    /// stores opens as before.
    func keepsMessagesInProduct(productId: String, roomId: String) async throws -> Bool {
        let product = try ProductId(productId)
        var failures = 0
        while true {
            do {
                return try await handle.room(productId: product, roomId: roomId)?.config.productSource == true
            } catch ChatStoreError.Database(_) where failures < 3 {
                try await Task.sleep(for: .milliseconds(100 << failures))
                failures += 1
            }
        }
    }
}

extension ChatFeed {
    /// The window of a room whose product keeps its messages, in the models the chat draws. The host keeps no order
    /// of its own for these messages, so the place of each one in the window is its order. A reply whose message is
    /// outside the window quotes what the product gave for it.
    init(window: NativeProductRoomWindow, ref: ProductRoomRef) {
        let rows = window.messages.enumerated().map { index, shown in
            NativeChatMessage(shown: shown, roomId: ref.roomId, order: Int64(index) + 1)
        }
        let held = Set(window.messages.map(\.message.messageId))
        var quoted: [String: NativeChatMessage] = [:]
        for shown in window.messages {
            guard let reply = shown.message.reply, !held.contains(reply.messageId),
                  let preview = reply.preview else { continue }
            quoted[reply.messageId] = NativeChatMessage(
                quoting: reply.messageId,
                preview: preview,
                timestamp: shown.message.timestamp,
                roomId: ref.roomId
            )
        }
        self.init(
            messages: RustNativeProductRoomStore.localMessages(
                from: rows,
                chatId: ref.chatId,
                productId: ref.productId
            ),
            paging: ChatPagingState(
                older: ChatPagingState.Edge(window.older),
                newer: ChatPagingState.Edge(window.newer)
            ),
            failedSends: ChatFailedSend.byMessage(in: rows),
            replyPreviews: quoted.mapValues { row in
                RustNativeProductRoomStore.localMessage(from: row, chatId: ref.chatId, productId: ref.productId)
            },
            keptByProduct: true,
            isReady: window.readiness == .ready,
            unseenReactionTargets: rows.compactMap { row in
                row.reactions.contains(where: \.unseen) ? row.messageId : nil
            }
        )
    }
}

private extension ChatPagingState.Edge {
    init(_ edge: NativeProductRoomEdge) {
        switch edge {
        case .loading: self = .loading
        case .more: self = .more
        case .end: self = .end
        case .failed: self = .failed
        }
    }
}

private extension NativeChatMessage {
    /// The message as the host store would answer it, so it maps as the messages of a room the host stores.
    init(shown: NativeProductRoomMessage, roomId: String, order: Int64) {
        let message = shown.message
        self.init(
            storedId: message.messageId,
            messageId: message.messageId,
            roomId: roomId,
            author: message.origin.participantId == productUserParticipantId ? .user : .product,
            origin: message.origin,
            timestamp: message.timestamp,
            body: message.body,
            status: message.status,
            replyTo: message.reply?.messageId,
            replyToMessageId: message.reply?.messageId,
            editedAt: message.editedAt,
            request: message.request,
            order: order,
            unread: shown.unread,
            reactions: message.reactions,
            revision: nil,
            outbox: shown.outbox
        )
    }

    /// The quoted message as the product gave it, for a reply whose message is outside the window. It quotes only;
    /// the screen draws no row for it.
    init(quoting messageId: String, preview: ChatReplyPreview, timestamp: UInt64, roomId: String) {
        self.init(
            storedId: messageId,
            messageId: messageId,
            roomId: roomId,
            author: preview.origin.participantId == productUserParticipantId ? .user : .product,
            origin: preview.origin,
            timestamp: timestamp,
            body: preview.body,
            status: .sent,
            replyTo: nil,
            replyToMessageId: nil,
            editedAt: nil,
            request: false,
            order: 0,
            unread: false,
            reactions: [],
            revision: nil
        )
    }
}

/// The room whose product keeps its messages that the chat screen shows, and the notices of what its product
/// refused.
final class ProductKeptScreen: @unchecked Sendable {
    private struct State {
        var room: ProductKeptRoom?
        /// The latest screen that started opening a room. An older one that finishes opening later shows nothing.
        var lastReservation: UInt64 = 0
        /// The stream of the screen that listens now. A screen that stops listening clears only its own.
        var refusals: (listener: UInt64, continuation: AsyncStream<String>.Continuation)?
        var lastListener: UInt64 = 0
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    var room: ProductKeptRoom? {
        state.withLock { $0.room }
    }

    /// Reserves the screen for a room about to open.
    func reserve() -> UInt64 {
        state.withLock { state in
            state.lastReservation += 1
            return state.lastReservation
        }
    }

    /// Shows the room a reservation opened, and closes the one shown before. A room opened under an older
    /// reservation closes instead: a newer screen took its place while it opened.
    func show(_ room: ProductKeptRoom, reservation: UInt64) -> Bool {
        let (shown, previous) = state.withLock { state -> (Bool, ProductKeptRoom?) in
            guard state.lastReservation == reservation else { return (false, nil) }
            defer { state.room = room }
            return (true, state.room)
        }
        if let previous, previous !== room {
            previous.close()
        }
        if !shown {
            room.close()
        }
        return shown
    }

    func hide(_ room: ProductKeptRoom) {
        state.withLock { state in
            if state.room === room {
                state.room = nil
            }
        }
        room.close()
    }

    /// One notice for each action the product refuses from now on, while the caller iterates.
    func refusalNotices() -> AsyncStream<String> {
        let (notices, continuation) = AsyncStream.makeStream(of: String.self)
        let listener = state.withLock { state in
            state.lastListener += 1
            state.refusals = (state.lastListener, continuation)
            return state.lastListener
        }
        continuation.onTermination = { [weak self] _ in
            self?.state.withLock { state in
                if state.refusals?.listener == listener {
                    state.refusals = nil
                }
            }
        }
        return notices
    }

    /// The room the screen shows and the screen that listens for refusals, as the user acts. Nil when no room is
    /// shown.
    func actionContext() -> ProductKeptActionContext? {
        state.withLock { state in
            state.room.map { ProductKeptActionContext(room: $0, listener: state.refusals?.listener) }
        }
    }

    func reportReply(_ outcome: NativeProductRoomActionOutcome, in context: ProductKeptActionContext) throws {
        if case .quoteUnavailable = outcome {
            guard let current = actionContext(), current.room === context.room,
                  current.listener == context.listener else { return }
            throw ProductRoomStoreError.unknownMessage
        }
        report(outcome, of: .message, in: context)
    }

    /// Tells the user when the product refused `action`. An unknown outcome shows nothing: the product's next feed
    /// update shows what it did. The notice reaches only the screen that listened when the user acted, and only
    /// while it still shows the room the user acted in: a screen that closed and opened again meanwhile shows the
    /// window as it is now, not a late notice.
    func report(
        _ outcome: NativeProductRoomActionOutcome,
        of action: NativeChatRefusedAction,
        in context: ProductKeptActionContext
    ) {
        guard case let .refused(reason) = outcome else { return }
        let notice = reason ?? action.notice
        let continuation = state.withLock { state -> AsyncStream<String>.Continuation? in
            guard state.room === context.room, let refusals = state.refusals,
                  refusals.listener == context.listener else { return nil }
            return refusals.continuation
        }
        continuation?.yield(notice)
    }
}

/// Where the user acted: the room the screen showed and the screen that listened for refusals.
struct ProductKeptActionContext {
    let room: ProductKeptRoom
    fileprivate let listener: UInt64?
}
