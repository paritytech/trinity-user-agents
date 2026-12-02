import Foundation
import os
import AsyncExtensions
import Products
import TrUAPIHost
@testable import polkadot_app

final class StubWorkerRuntime: ProductWorkerRuntime, @unchecked Sendable {
    private let states = AsyncCurrentValueSubject<[ProductId: NativeWorkerExecutionState]>([:])
    private let observations = OSAllocatedUnfairLock(initialState: (started: 0, cancelled: 0))
    private let delivered = AsyncStream<Void>.makeStream()

    let references = StubWorkerReferences()

    var readinessObservations: (started: Int, cancelled: Int) { observations.withLock { $0 } }
    var executionsDelivered: AsyncStream<Void> { delivered.stream }

    func claimWorker(productId: ProductId) -> any WorkerClaim {
        references.claim(productId) { [self] in
            await workerExecutionState(productId: productId).first { $0.execution != nil }?.execution
        }
    }

    func publish(_ executions: [ProductId: MockProductExecution]) {
        states.send(executions.mapValues { .running(execution: $0) })
    }

    func workerExecutionState(productId: ProductId) -> AsyncStream<NativeWorkerExecutionState> {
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
final class NoWorkerEngine: WorkerEngine, Sendable {
    func start(productId _: ProductId, attempt _: WorkerAttempt, host _: NativeTrUApiHostRuntime) {}
    func stop(productId _: ProductId, attemptId _: UInt64) {}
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

    func claim(_ productId: ProductId, wait: @escaping @Sendable () async -> NativeWorkerExecution?) -> any WorkerClaim {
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
        let wait: @Sendable () async -> NativeWorkerExecution?
        let onRelease: @Sendable () -> Void

        func waitForExecution() async -> NativeWorkerExecution? { await wait() }
        func release() { onRelease() }
    }
}
