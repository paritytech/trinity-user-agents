import Foundation
import os
import AsyncExtensions
import Products
import TrUAPIHost
@testable import polkadot_app

final class StubWorkerRuntime: ProductWorkerRuntime, ProductWorkerRuntimeProviding, @unchecked Sendable {
    private let states = AsyncCurrentValueSubject<[ProductId: WorkerState]>([:])
    private let observations = OSAllocatedUnfairLock(initialState: (started: 0, cancelled: 0))
    private let delivered = AsyncStream<Void>.makeStream()

    let references = StubWorkerReferences()
    var duringClaim: @Sendable () -> Void = {}

    var readinessObservations: (started: Int, cancelled: Int) { observations.withLock { $0 } }
    var executionsDelivered: AsyncStream<Void> { delivered.stream }

    func sharedRuntime() -> any ProductWorkerRuntime { self }

    func claimWorker(productId: ProductId) -> (any WorkerClaim)? {
        defer { duringClaim() }
        return references.claim(productId) { [self] in
            await workerExecutionState(productId: productId).first { $0.execution != nil }?.execution
        }
    }

    func publish(_ executions: [ProductId: MockProductExecution]) {
        states.send(executions.mapValues { .running(execution: $0) })
    }

    func publishWorkerRendererAction(productId: ProductId, action: HostRendererActionSubscribeItem) throws {
        guard case let .running(execution) = states.value[productId] else { throw ProductRuntimeError.NotConnected }
        try (execution as? MockProductExecution)?.publishRendererAction(action: action)
    }

    func workerExecutionState(productId: ProductId) -> AsyncStream<WorkerState> {
        observations.withLock { $0.started += 1 }
        let iterator = StateIterator(states.makeAsyncIterator())
        return AsyncStream(unfolding: { [delivered] in
            guard let snapshot = await iterator.next() else { return nil }
            delivered.continuation.yield(())
            return snapshot[productId] ?? .pending
        }, onCancel: { [observations] in
            observations.withLock { $0.cancelled += 1 }
        })
    }
}

/// A worker engine for a runtime whose test starts no worker.
final class NoWorkerEngine: WorkerEngine, WorkerLaunch, Sendable {
    func start(attempt _: WorkerAttempt) -> any WorkerLaunch { self }
    func stop() {}
}

/// A worker engine that hands each start to the test, which opens and loads it.
final class RecordingWorkerEngine: WorkerEngine, Sendable {
    let attempts = AsyncStream<WorkerAttempt>.makeStream()

    func start(attempt: WorkerAttempt) -> any WorkerLaunch {
        attempts.continuation.yield(attempt)
        return NoWorkerEngine()
    }
}

/// Each observer advances its iterator in the same task that consumes the returned stream.
private final class StateIterator<Iterator: AsyncIteratorProtocol>: @unchecked Sendable {
    private var iterator: Iterator

    init(_ iterator: Iterator) { self.iterator = iterator }

    func next() async -> Iterator.Element? { try? await iterator.next() }
}

/// The requests a handler makes, recorded rather than counted by the core.
///
/// Handlers ask and give back from their own tasks while the test reads these
/// from its own, so the records are locked. Appending to a bare array from two
/// threads is a data race, and the test that reads it fails at random.
final class StubWorkerReferences: @unchecked Sendable {
    private let records = OSAllocatedUnfairLock(
        initialState: (acquired: [ProductId](), released: [ProductId](), releaseCounts: [Int]())
    )

    var releaseCounts: [Int] { records.withLock { $0.releaseCounts } }
    var acquired: [ProductId] { records.withLock { $0.acquired } }
    var released: [ProductId] { records.withLock { $0.released } }

    func claim(_ productId: ProductId, wait: @escaping @Sendable () async -> WorkerExecution?) -> any WorkerClaim {
        let index = records.withLock {
            $0.acquired.append(productId)
            $0.releaseCounts.append(0)
            return $0.releaseCounts.count - 1
        }
        return Claim(wait: wait) { [self] in
            records.withLock {
                $0.releaseCounts[index] += 1
                $0.released.append(productId)
            }
        }
    }

    private struct Claim: WorkerClaim {
        let wait: @Sendable () async -> WorkerExecution?
        let onRelease: @Sendable () -> Void

        func waitForExecution() async -> WorkerExecution? { await wait() }
        func release() { onRelease() }
    }
}
