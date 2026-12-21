import Foundation
import os
import TrUAPIHost

/// Owns the one Rust chat store handle of the app process.
///
/// The store opens with its file in the backup-excluded app group directory and imports the
/// legacy model 61 product rooms once, before the handle is handed out. The same handle is
/// installed on the shared runtime before any product execution opens, and every native reader
/// and writer draws from it. When the store cannot open or the legacy rooms cannot be read, the
/// decision stays failed for the process and product rooms fail closed instead of falling back to
/// the native product-room writers.
final class ProductChatStoreProvider: Sendable {
    static let shared = ProductChatStoreProvider()

    /// Which storage serves a chat, as far as product rooms are concerned.
    enum RoomAccess: Sendable {
        /// The Rust store owns the room (or will, for a room with no legacy row).
        case rust
        /// A non-product chat: person chats and roomless bots.
        case native
        /// A legacy product room kept read-only in native storage because its import failed.
        case readOnly
    }

    struct Prepared: Sendable {
        let store: RustNativeProductRoomStore
        let handle: NativeChatStore
        /// How the Rust store sees each legacy product room it read.
        let legacyOwnership: [ProductRoomRef: LegacyRoomOwnership]
    }

    private enum Outcome: Sendable {
        case ready(Prepared)
        case failed(ProductRoomStoreError, RustNativeProductRoomStore?)

        var store: RustNativeProductRoomStore? {
            switch self {
            case let .ready(prepared): prepared.store
            case let .failed(_, store): store
            }
        }
    }

    private enum Phase: Sendable {
        case idle
        case opening(Task<Outcome, Never>)
        case resolved(Outcome)
        case closing
        case retryClose(RustNativeProductRoomStore)
        case closed
    }

    private struct State: Sendable {
        var phase: Phase = .idle
        weak var installedRuntime: TrUAPIHostRuntime?
    }

    private let makeStore: @Sendable () throws -> RustNativeProductRoomStore
    private let importer: LegacyProductRoomImporter
    private let lock = OSAllocatedUnfairLock(initialState: State())

    init(
        makeStore: @escaping @Sendable () throws -> RustNativeProductRoomStore = {
            try RustNativeProductRoomStore.open()
        },
        importer: LegacyProductRoomImporter = LegacyProductRoomImporter()
    ) {
        self.makeStore = makeStore
        self.importer = importer
    }

    // MARK: - Preparation and reading

    /// Foreground and headless startup await the same import before creating dashboard services.
    @discardableResult
    func prepare() async throws -> Prepared {
        let opening: Task<Outcome, Never>? = lock.withLock { state in
            switch state.phase {
            case .idle:
                let task = Task.detached(priority: .userInitiated) { [self] in
                    let result = await openAndImport()
                    lock.withLock { current in
                        if case .opening = current.phase { current.phase = .resolved(result) }
                    }
                    return result
                }
                state.phase = .opening(task)
                return task
            case let .opening(task): return task
            default: return nil
            }
        }
        _ = await opening?.value
        return try prepared()
    }

    private func openAndImport() async -> Outcome {
        guard let store = try? makeStore() else { return .failed(.failedToOpen, nil) }
        do {
            let report = try await importer.importAll(store: store.handle)
            return .ready(Prepared(store: store, handle: store.handle, legacyOwnership: report.ownership))
        } catch {
            let failure = error as? ProductRoomStoreError ?? .importFailed(String(describing: error))
            do {
                try await store.closeForReset()
                return .failed(failure, nil)
            } catch {
                return .failed(failure, store)
            }
        }
    }

    private func prepared() throws -> Prepared {
        try lock.withLock { state in
            switch state.phase {
            case let .resolved(.ready(prepared)): return prepared
            case let .resolved(.failed(error, _)): throw error
            case .idle, .opening: throw ProductRoomStoreError.failedToOpen
            case .closing, .retryClose, .closed: throw ProductRoomStoreError.shuttingDown
            }
        }
    }

    func store() throws -> any ProductRoomStoring {
        try prepared().store
    }

    /// A native-only session has no Rust rooms to check. A failed import cannot prove that.
    func storeForRemoval() throws -> (any ProductRoomStoring)? {
        let idle = lock.withLock { if case .idle = $0.phase { true } else { false } }
        return idle ? nil : try store()
    }

    /// The installed runtime carries the same handle every native reader uses.
    func install(on runtime: TrUAPIHostRuntime) -> Bool {
        lock.withLock { state in
            guard case let .resolved(.ready(prepared)) = state.phase,
                  runtime.setChatStore(prepared.handle) else { return false }
            state.installedRuntime = runtime
            return true
        }
    }

    /// Whether a live runtime serves product rooms from this store.
    var isInstalled: Bool {
        lock.withLock { $0.installedRuntime != nil }
    }

    /// Which storage serves the chat.
    ///
    /// A legacy room whose import failed permanently or transiently stays on Core Data and is
    /// read-only. A room the legacy import never saw is a Rust product-room candidate. Person
    /// chats and roomless bots stay native. If the store decision failed, product rooms stay on
    /// the Rust path so the store fails closed instead of writing native rows.
    func roomAccess(_ chatId: Chat.Id) -> RoomAccess {
        guard
            let productId = chatId.extensionId,
            let roomId = chatId.roomId,
            !roomId.isEmpty,
            (try? ProductId(productId)) != nil
        else {
            return .native
        }
        let ref = ProductRoomRef(productId: productId, roomId: roomId)
        guard let ownership = try? prepared().legacyOwnership[ref] else {
            return .rust
        }
        switch ownership {
        case .imported:
            return .rust
        case .blocked, .pending:
            return .readOnly
        case .unknown:
            return .readOnly
        }
    }

    /// Whether this chat is a product room whose storage is the Rust store.
    func isRustRoom(_ chatId: Chat.Id) -> Bool {
        roomAccess(chatId) == .rust
    }

    /// Whether this legacy product room stays visible in native storage, read-only.
    func isReadOnlyRoom(_ chatId: Chat.Id) -> Bool {
        roomAccess(chatId) == .readOnly
    }

    // MARK: - Reset

    /// Shuts the store down for a factory reset, before anything is destroyed.
    ///
    /// The gate flips first: from that moment `store()` and `isRustRoom` see a shutting-down state
    /// and no concurrent reader can reopen the file. Only then is the native handle closed. A close
    /// error throws and leaves the gate shut; the reset aborts rather than wipe around an open
    /// database.
    func closeForReset(
        close: @Sendable (RustNativeProductRoomStore) async throws -> Void = { try await $0.closeForReset() }
    ) async throws {
        let previous = try lock.withLock { state in
            if case .closing = state.phase { throw ProductRoomStoreError.failedToClose }
            state.installedRuntime = nil
            defer { state.phase = .closing }
            return state.phase
        }
        let store: RustNativeProductRoomStore? = switch previous {
        case let .opening(task): await task.value.store
        case let .resolved(result): result.store
        case let .retryClose(store): store
        default: nil
        }
        if let store {
            do {
                try await close(store)
            } catch {
                lock.withLock { $0.phase = .retryClose(store) }
                throw ProductRoomStoreError.failedToClose
            }
        }
        lock.withLock { $0.phase = .closed }
    }

    /// Forgets the closed decision once the reset removed the files, so a later open starts fresh.
    func reset() {
        lock.withLock { state in
            if case .closed = state.phase { state.phase = .idle }
        }
    }
}
