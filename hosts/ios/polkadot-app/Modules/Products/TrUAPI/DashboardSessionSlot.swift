import Foundation
import os

/// Holds what the Dashboard session attached to the Core serves it with, if any.
final class DashboardSessionSlot<Value>: Sendable {
    /// One session's value. Its identity tells whether that session is still the attached one.
    final class Attachment: @unchecked Sendable {
        let value: Value

        init(value: Value) {
            self.value = value
        }
    }

    private struct State {
        var current: Attachment?
        var observers: [UUID: AsyncStream<Attachment?>.Continuation] = [:]
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    var current: Attachment? {
        state.withLock { $0.current }
    }

    func attach(_ value: Value) {
        replace(with: Attachment(value: value))
    }

    func detach() {
        replace(with: nil)
    }

    /// Ends every wait for a next session with a `CancellationError`. For use while detached.
    func cancelWaits() {
        // Finished outside the lock, which each stream's termination takes.
        let ended = state.withLock { state in
            defer { state.observers = [:] }
            return Array(state.observers.values)
        }
        ended.forEach { $0.finish() }
    }

    /// The current attachment first, then each change. A slow reader gets only the latest one.
    ///
    /// Not an `AsyncCurrentValueSubject`: that keeps a finished reader's buffer, which would hold
    /// the Coinage of every later session for as long as the Core lives.
    func changes() -> AsyncStream<Attachment?> {
        let (stream, continuation) = AsyncStream<Attachment?>.makeStream(bufferingPolicy: .bufferingNewest(1))
        let observerId = UUID()

        continuation.onTermination = { [state] _ in
            state.withLock { $0.observers[observerId] = nil }
        }
        state.withLock { state in
            state.observers[observerId] = continuation
            continuation.yield(state.current)
        }

        return stream
    }

    /// The attached session, or the next one when none is attached.
    func next() async throws -> Attachment {
        for await case let attachment? in changes() {
            return attachment
        }
        throw CancellationError()
    }

    /// The result of `work`, which is cancelled once `attachment` is replaced. Nil when it was cut
    /// off that way: what a stopping session's engine fails with is not an answer.
    func whileAttached<Output: Sendable>(
        _ attachment: Attachment,
        _ work: @escaping @Sendable () async throws -> Output
    ) async throws -> Output? {
        try await withThrowingTaskGroup(of: Output?.self) { group in
            group.addTask {
                do {
                    return try await work()
                } catch where self.current !== attachment {
                    return nil
                }
            }
            group.addTask {
                for await current in self.changes() where current !== attachment {
                    break
                }
                return nil
            }

            // Both are awaited, so a result that came during a detach still counts.
            let first = try await group.next() ?? nil
            group.cancelAll()
            let second = try await group.next() ?? nil
            return first ?? second
        }
    }
}

private extension DashboardSessionSlot {
    func replace(with attachment: Attachment?) {
        state.withLock { state in
            state.current = attachment
            for observer in state.observers.values {
                observer.yield(attachment)
            }
        }
    }
}
