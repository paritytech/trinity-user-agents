import Foundation
import TrUAPIHost

extension LegacyProductRoomImporter {
    func importRoom(
        _ header: LegacyRoomHeader,
        productId: ProductId,
        productNames: [String: String],
        store: NativeChatStore
    ) async throws -> LegacyRoomOwnership {
        let ownership: LegacyRoomOwnership
        do {
            ownership = try await store.legacyRoomOwnership(productId: productId, roomId: header.roomId)
        } catch {
            throw ProductRoomStoreError.importFailed("legacy room ownership could not be read: \(error)")
        }
        switch ownership {
        case .imported:
            return .imported
        case .blocked:
            return .blocked
        case .pending:
            break
        case .unknown:
            // Persist native ownership before reading so an interrupt or crash
            // cannot let a product create an empty Rust copy meanwhile.
            do {
                try await store.markLegacyRoomPending(productId: productId, roomId: header.roomId)
            } catch {
                throw ProductRoomStoreError.importFailed("legacy room pending marker was not persisted: \(error)")
            }
        }

        return try await importPendingRoom(
            header,
            productId: productId,
            productNames: productNames,
            store: store
        )
    }

    func importPendingRoom(
        _ header: LegacyRoomHeader,
        productId: ProductId,
        productNames: [String: String],
        store: NativeChatStore
    ) async throws -> LegacyRoomOwnership {
        let attempts = 3
        for attempt in 0..<attempts {
            do {
                let room = try await readRoom(header, productId: productId, productNames: productNames)
                _ = try await store.importProductRoom(room: room)
                return .imported
            } catch is CancellationError {
                // The pending marker keeps native ownership until a later launch retries.
                throw CancellationError()
            } catch let error as UnsupportedRoomError {
                return try await blockIncompatible(
                    error,
                    header: header,
                    productId: productId,
                    store: store
                )
            } catch let error as ChatStoreError where Self.isIncompatibleStoreError(error) {
                return try await blockIncompatible(
                    UnsupportedRoomError(reason: "\(error)"),
                    header: header,
                    productId: productId,
                    store: store
                )
            } catch {
                if attempt + 1 < attempts {
                    try await Task.sleep(for: .milliseconds(100 << attempt))
                    continue
                }
                logger.warning("[chat-store] legacy product room \(header.identifier) waits for retry: \(error)")
                return .pending
            }
        }
        return .pending
    }

    func blockIncompatible(
        _ error: UnsupportedRoomError,
        header: LegacyRoomHeader,
        productId: ProductId,
        store: NativeChatStore
    ) async throws -> LegacyRoomOwnership {
        logger.warning("[chat-store] legacy product room \(header.identifier) stays native read-only: \(error.reason)")
        return try await blockPermanently(productId: productId, roomId: header.roomId, store: store)
    }

    func blockPermanently(
        productId: ProductId,
        roomId: String,
        store: NativeChatStore
    ) async throws -> LegacyRoomOwnership {
        do {
            try await store.blockLegacyRoom(productId: productId, roomId: roomId)
            let ownership = try await store.legacyRoomOwnership(productId: productId, roomId: roomId)
            switch ownership {
            case .imported, .blocked, .pending:
                return ownership
            case .unknown:
                throw ProductRoomStoreError.importFailed("legacy room ownership was not persisted")
            }
        } catch let error as ProductRoomStoreError {
            throw error
        } catch {
            throw ProductRoomStoreError.importFailed("legacy room block was not persisted: \(error)")
        }
    }

    private static func isIncompatibleStoreError(_ error: ChatStoreError) -> Bool {
        switch error {
        case .InvalidData, .ImportConflict, .UnsupportedConfig:
            true
        default:
            false
        }
    }

    func withTransientRetry<T>(_ operation: () async throws -> T) async throws -> T {
        let attempts = 3
        var lastError: Error?
        for attempt in 0..<attempts {
            do {
                return try await operation()
            } catch is CancellationError {
                throw CancellationError()
            } catch let error as UnsupportedRoomError {
                throw error
            } catch {
                lastError = error
                if attempt + 1 < attempts {
                    try await Task.sleep(for: .milliseconds(100 << attempt))
                }
            }
        }
        throw lastError ?? ProductRoomStoreError.importFailed("legacy room read failed")
    }
}
