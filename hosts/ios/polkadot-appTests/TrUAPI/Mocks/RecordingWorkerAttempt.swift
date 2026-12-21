import StructuredConcurrency
import StructuredConcurrencyTestSupport
import TrUAPIHost

/// A worker attempt that records what its engine reports to the core.
final class RecordingWorkerAttempt: WorkerAttempt, @unchecked Sendable {
    enum Event: Equatable, Sendable {
        case started
        case failed(String)
    }

    let events = AsyncStream<Event>.makeStream()
    deinit { events.continuation.finish() }

    override func moduleStarted() -> Bool {
        events.continuation.yield(.started)
        return true
    }

    override func failed(reason: String) -> Bool {
        events.continuation.yield(.failed(reason))
        return true
    }

    func nextEvent() async throws -> Event? {
        try await withTimeout(.hangGuard) { [events] in
            var iterator = events.stream.makeAsyncIterator()
            return await iterator.next()
        }
    }
}
