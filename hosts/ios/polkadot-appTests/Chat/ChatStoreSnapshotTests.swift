import Foundation
import os
import SQLite3
import Testing
@testable import polkadot_app

@Suite("Chat store snapshot")
struct ChatStoreSnapshotTests {
    private let valid = ChatStoreSnapshot(
        ready: true, rustOwnedRoomIdentifiers: [], rustBadgeContributions: [:], rustBadgeTotal: 3, productIds: []
    )

    @Test(.timeLimit(.minutes(1)))
    func badgeSurvivesInitialAndLaterRevisionFailures() async throws {
        let attempts = OSAllocatedUnfairLock(initialState: 0)
        let first = AsyncThrowingStream<UInt64, Error>.makeStream()
        let recovered = AsyncThrowingStream<UInt64, Error>.makeStream()
        let snapshots = UnreadMessageCountService.snapshotStream(revisions: {
            let attempt = attempts.withLock { count in count += 1; return count }
            if attempt == 2 { return first.stream }
            if attempt == 4 { return recovered.stream }
            return AsyncThrowingStream { $0.finish(throwing: ProductRoomStoreError.failedToOpen) }
        }, provider: {
            attempts.withLock { $0 == 2 } ? valid : ChatStoreSnapshot(
                ready: true, rustOwnedRoomIdentifiers: [], rustBadgeContributions: [:], rustBadgeTotal: 0, productIds: []
            )
        })
        var iterator = snapshots.makeAsyncIterator()
        first.continuation.yield(1)
        #expect(try await iterator.next()?.rustBadgeTotal == 3)
        first.continuation.finish(throwing: ProductRoomStoreError.failedToOpen)
        recovered.continuation.yield(1)
        #expect(try await iterator.next()?.rustBadgeTotal == 0)
        recovered.continuation.finish()
        #expect(try await iterator.next() == nil)
        #expect(attempts.withLock { $0 } == 4)
    }

    @Test(.timeLimit(.minutes(1)))
    func transientReadFailureRecoversWithoutAnotherCommit() async throws {
        let reads = OSAllocatedUnfairLock(initialState: 0)
        let stream = ChatStoreObservation.snapshots(revisions: {
            AsyncThrowingStream { $0.yield(7); $0.finish() }
        }) {
            let attempt = reads.withLock { count in count += 1; return count }
            guard attempt > 1 else { throw ProductRoomStoreError.failedToOpen }
            return attempt
        }
        var iterator = stream.makeAsyncIterator()
        #expect(try await iterator.next() == 2)
        #expect(try await iterator.next() == nil)
    }

    @Test(.timeLimit(.minutes(1)))
    func exhaustedRetriesFallBackOnceWhenNoBadgeHasArrived() async throws {
        let attempts = OSAllocatedUnfairLock(initialState: 0)
        let snapshots = UnreadMessageCountService.snapshotStream(revisions: {
            attempts.withLock { $0 += 1 }
            return AsyncThrowingStream { $0.finish(throwing: ProductRoomStoreError.failedToOpen) }
        }, provider: { valid })
        var iterator = snapshots.makeAsyncIterator()
        #expect(try await iterator.next() == valid)
        #expect(try await iterator.next() == nil)
        #expect(attempts.withLock { $0 } == 4)
    }

    @Test(.timeLimit(.minutes(1)))
    func aPersistentReadFailureNeverReplacesTheLastGoodBadgeWithAnEmptyRead() async throws {
        let reads = OSAllocatedUnfairLock(initialState: 0)
        let snapshots = UnreadMessageCountService.snapshotStream(revisions: {
            AsyncThrowingStream { continuation in
                continuation.yield(1)
                continuation.yield(2)
                continuation.finish()
            }
        }, provider: {
            let count = reads.withLock { value in value += 1; return value }
            return count == 1 ? valid : .empty
        })
        var iterator = snapshots.makeAsyncIterator()
        #expect(try await iterator.next() == valid)
        #expect(try await iterator.next() == nil)
        #expect(reads.withLock { $0 } == 5)
    }

    @Test(.timeLimit(.minutes(1)))
    func disposingAReaderCancelsItsUpstream() async throws {
        let started = AsyncStream<Void>.makeStream()
        let stopped = AsyncStream<Void>.makeStream()
        let consumer = Task {
            let values = ChatStoreObservation.snapshots(revisions: {
                AsyncThrowingStream { continuation in
                    continuation.onTermination = { _ in stopped.continuation.yield(()) }
                    started.continuation.yield(())
                }
            }, read: { 1 })
            for try await _ in values { Issue.record("An idle store emitted an update") }
        }
        var starts = started.stream.makeAsyncIterator()
        var stops = stopped.stream.makeAsyncIterator()
        _ = await starts.next()
        consumer.cancel()
        try await consumer.value
        _ = await stops.next()
    }

    @Test("one snapshot reads ownership, badge contributions and products together")
    func readsViews() throws {
        let path = try makeDatabase { db in
            try exec("PRAGMA user_version = \(ChatStoreSnapshot.expectedSchemaVersion)", on: db)
            try exec("CREATE TABLE chat_legacy_room_ownership (product_id TEXT, room_id TEXT, owner TEXT)", on: db)
            try exec("CREATE TABLE chat_badge_contributions (product_id TEXT, room_id TEXT, contribution INTEGER)", on: db)
            try exec("CREATE TABLE chat_rooms (product_id TEXT)", on: db)
            try exec("INSERT INTO chat_legacy_room_ownership VALUES ('jollity.paseo', 'lobby', 'rust')", on: db)
            try exec("INSERT INTO chat_legacy_room_ownership VALUES ('jollity.paseo', 'old', 'rust')", on: db)
            try exec("INSERT INTO chat_badge_contributions VALUES ('jollity.paseo', 'lobby', 2)", on: db)
            try exec("INSERT INTO chat_rooms VALUES ('jollity.paseo')", on: db)
        }
        defer { try? FileManager.default.removeItem(atPath: path) }

        let snapshot = ChatStoreSnapshot.load(at: path)

        #expect(snapshot.ready)
        #expect(snapshot.rustOwnedRoomIdentifiers == [
            "1:jollity.paseo:lobby",
            "1:jollity.paseo:old"
        ])
        #expect(snapshot.rustBadgeContributions == ["1:jollity.paseo:lobby": 2])
        #expect(snapshot.rustBadgeTotal == 2)
        #expect(snapshot.productIds == ["jollity.paseo"])
    }

    @Test("a file on another schema version reads as empty", arguments: [0, 1, 2, 4])
    func wrongSchema(version: Int) throws {
        let path = try makeDatabase { db in
            try exec("PRAGMA user_version = \(version)", on: db)
            try exec("CREATE TABLE chat_legacy_room_ownership (product_id TEXT, room_id TEXT, owner TEXT)", on: db)
            try exec("CREATE TABLE chat_badge_contributions (product_id TEXT, room_id TEXT, contribution INTEGER)", on: db)
            try exec("CREATE TABLE chat_rooms (product_id TEXT)", on: db)
        }
        defer { try? FileManager.default.removeItem(atPath: path) }

        #expect(ChatStoreSnapshot.load(at: path) == .empty)
    }

    @Test("the version alone does not establish room ownership")
    func missingViews() throws {
        let path = try makeDatabase { db in
            try exec("PRAGMA user_version = \(ChatStoreSnapshot.expectedSchemaVersion)", on: db)
            try exec("CREATE TABLE chat_rooms (product_id TEXT)", on: db)
        }
        defer { try? FileManager.default.removeItem(atPath: path) }

        #expect(ChatStoreSnapshot.load(at: path) == .empty)
    }

    @Test("a missing file reads as empty")
    func missingFile() {
        let path = FileManager.default.temporaryDirectory
            .appendingPathComponent("missing-\(UUID().uuidString).sqlite").path
        #expect(ChatStoreSnapshot.load(at: path) == .empty)
    }
}

private extension ChatStoreSnapshotTests {
    enum DatabaseError: Error {
        case open
        case exec(String)
    }

    func makeDatabase(_ configure: (OpaquePointer) throws -> Void) throws -> String {
        let path = FileManager.default.temporaryDirectory
            .appendingPathComponent("chat-snapshot-\(UUID().uuidString).sqlite").path
        var db: OpaquePointer?
        guard sqlite3_open(path, &db) == SQLITE_OK, let db else {
            throw DatabaseError.open
        }
        defer { sqlite3_close(db) }
        try configure(db)
        return path
    }

    func exec(_ sql: String, on db: OpaquePointer) throws {
        guard sqlite3_exec(db, sql, nil, nil, nil) == SQLITE_OK else {
            throw DatabaseError.exec(sql)
        }
    }
}
