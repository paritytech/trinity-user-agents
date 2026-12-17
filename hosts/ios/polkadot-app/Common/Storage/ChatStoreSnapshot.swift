import Foundation
import SQLite3

/// A read-only snapshot of the shared chat store views.
///
/// The notification extension and the app badge read this without linking the TruAPI core and
/// without creating or migrating the file. SQLite opens the existing file read-only, checks the
/// schema version, and reads the shared views the Rust core publishes:
///
/// - `chat_legacy_room_ownership` excludes every room the Rust store owns, including an import
///   marker left after the room was deleted, from native Core Data counts.
/// - `chat_badge_contributions` counts the active Rust rooms once on the Rust side.
///
/// When the file is missing, not on the expected schema, or cannot be read, the snapshot is empty:
/// native rows still exist as the backup and are counted natively, and Rust adds nothing.
struct ChatStoreSnapshot: Equatable, Sendable {
    /// The schema version of `chat_store/schema.rs` the views below belong to.
    static let expectedSchemaVersion: UInt32 = 3

    /// Whether the file was read on the expected schema version.
    let ready: Bool
    /// Chat identifiers (`1:<productId>:<roomId>`) owned by the Rust store.
    let rustOwnedRoomIdentifiers: Set<String>
    /// Per-room badge contribution, keyed by chat identifier (`1:<productId>:<roomId>`).
    let rustBadgeContributions: [String: UInt64]
    /// Sum of the active Rust room contributions.
    let rustBadgeTotal: UInt64
    /// Products with active rooms in the store.
    let productIds: Set<String>

    static let empty = ChatStoreSnapshot(
        ready: false,
        rustOwnedRoomIdentifiers: [],
        rustBadgeContributions: [:],
        rustBadgeTotal: 0,
        productIds: []
    )

    static func productRoomIdentifier(productId: String, roomId: String) -> String {
        "1:\(productId):\(roomId)"
    }

    static func load(at path: String) -> ChatStoreSnapshot {
        var database: OpaquePointer?
        let flags = SQLITE_OPEN_READONLY | SQLITE_OPEN_NOMUTEX
        guard sqlite3_open_v2(path, &database, flags, nil) == SQLITE_OK, let database else {
            if database != nil {
                sqlite3_close(database)
            }
            return .empty
        }
        defer { sqlite3_close(database) }
        sqlite3_busy_timeout(database, 500)

        // One read transaction spans the schema check and both views, so a
        // concurrent writer cannot make the ownership and badge reads disagree.
        guard sqlite3_exec(database, "BEGIN DEFERRED", nil, nil, nil) == SQLITE_OK else {
            return .empty
        }
        defer { sqlite3_exec(database, "ROLLBACK", nil, nil, nil) }

        guard let schemaVersion = querySchemaVersion(database),
              schemaVersion == expectedSchemaVersion
        else {
            return .empty
        }

        let ownership = queryRustOwnedRooms(database)
        let contributions = queryBadgeContributions(database)
        let products = queryProductIds(database)
        guard let ownership, let contributions, let products else {
            return .empty
        }

        sqlite3_exec(database, "COMMIT", nil, nil, nil)

        return ChatStoreSnapshot(
            ready: true,
            rustOwnedRoomIdentifiers: ownership,
            rustBadgeContributions: contributions,
            rustBadgeTotal: contributions.values.reduce(0, &+),
            productIds: products
        )
    }

    static func loadDefault() -> ChatStoreSnapshot {
        load(at: ChatDatabaseLocation.databaseURL.path)
    }
}

private extension ChatStoreSnapshot {
    static func querySchemaVersion(_ database: OpaquePointer) -> UInt32? {
        var statement: OpaquePointer?
        guard sqlite3_prepare_v2(database, "PRAGMA user_version", -1, &statement, nil) == SQLITE_OK,
              let statement
        else {
            return nil
        }
        defer { sqlite3_finalize(statement) }
        guard sqlite3_step(statement) == SQLITE_ROW else { return nil }
        return UInt32(truncatingIfNeeded: sqlite3_column_int64(statement, 0))
    }

    static func queryRustOwnedRooms(_ database: OpaquePointer) -> Set<String>? {
        let sql = "SELECT product_id, room_id FROM chat_legacy_room_ownership WHERE owner = 'rust'"
        var statement: OpaquePointer?
        guard sqlite3_prepare_v2(database, sql, -1, &statement, nil) == SQLITE_OK,
              let statement
        else {
            return nil
        }
        defer { sqlite3_finalize(statement) }

        var identifiers: Set<String> = []
        var step = sqlite3_step(statement)
        while step == SQLITE_ROW {
            if let productId = text(statement, column: 0), let roomId = text(statement, column: 1) {
                identifiers.insert(productRoomIdentifier(productId: productId, roomId: roomId))
            }
            step = sqlite3_step(statement)
        }
        return step == SQLITE_DONE ? identifiers : nil
    }

    static func queryBadgeContributions(
        _ database: OpaquePointer
    ) -> [String: UInt64]? {
        let sql = "SELECT product_id, room_id, contribution FROM chat_badge_contributions"
        var statement: OpaquePointer?
        guard sqlite3_prepare_v2(database, sql, -1, &statement, nil) == SQLITE_OK,
              let statement
        else {
            return nil
        }
        defer { sqlite3_finalize(statement) }

        var rows: [String: UInt64] = [:]
        var step = sqlite3_step(statement)
        while step == SQLITE_ROW {
            if let productId = text(statement, column: 0), let roomId = text(statement, column: 1) {
                let contribution = sqlite3_column_int64(statement, 2)
                let identifier = productRoomIdentifier(productId: productId, roomId: roomId)
                rows[identifier] = UInt64(max(0, contribution))
            }
            step = sqlite3_step(statement)
        }
        return step == SQLITE_DONE ? rows : nil
    }

    static func queryProductIds(_ database: OpaquePointer) -> Set<String>? {
        var statement: OpaquePointer?
        let sql = "SELECT DISTINCT product_id FROM chat_rooms"
        guard sqlite3_prepare_v2(database, sql, -1, &statement, nil) == SQLITE_OK,
              let statement
        else {
            return nil
        }
        defer { sqlite3_finalize(statement) }

        var productIds: Set<String> = []
        var step = sqlite3_step(statement)
        while step == SQLITE_ROW {
            if let productId = text(statement, column: 0) {
                productIds.insert(productId)
            }
            step = sqlite3_step(statement)
        }
        return step == SQLITE_DONE ? productIds : nil
    }

    static func text(_ statement: OpaquePointer, column: Int32) -> String? {
        guard let pointer = sqlite3_column_text(statement, column) else { return nil }
        return String(cString: pointer)
    }
}
