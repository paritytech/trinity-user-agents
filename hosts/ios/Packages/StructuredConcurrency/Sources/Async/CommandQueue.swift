import Foundation
import os

/// Runs commands one at a time in submission order. `submit` is synchronous, so the order is fixed at the call
/// site; use it where callers are not already serialized, such as UI taps. `SerialOperationQueue` is the sibling
/// for callers that await a result from inside one actor.
public final class CommandQueue<Command: Sendable>: @unchecked Sendable {
    private struct State {
        var drain: Task<Void, Never>?
        var isStopped = false
    }

    private let commands: AsyncStream<Command>
    private let continuation: AsyncStream<Command>.Continuation
    private let state = OSAllocatedUnfairLock(initialState: State())

    public init() {
        (commands, continuation) = AsyncStream.makeStream(bufferingPolicy: .unbounded)
    }

    deinit {
        stop()
    }

    /// Drains commands with `handler`, each awaited to completion before the next starts. Call once.
    public func start(_ handler: @escaping @Sendable (Command) async -> Void) {
        let commands = commands
        let drain = Task {
            for await command in commands {
                await handler(command)
            }
        }

        state.withLock { state in
            guard state.drain == nil, !state.isStopped else {
                drain.cancel()
                return
            }
            state.drain = drain
        }
    }

    /// Enqueues in call order; buffered until `start`, dropped after `stop`.
    public func submit(_ command: Command) {
        continuation.yield(command)
    }

    /// Finishes the stream and cancels the drain; later submissions are dropped.
    public func stop() {
        let drain = state.withLock { state -> Task<Void, Never>? in
            state.isStopped = true
            defer { state.drain = nil }
            return state.drain
        }
        continuation.finish()
        drain?.cancel()
    }
}
