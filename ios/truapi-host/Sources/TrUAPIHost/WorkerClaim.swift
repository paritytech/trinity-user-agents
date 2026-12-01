import Foundation
import os

public protocol WorkerClaim: Sendable {
    /// Returns the next ready execution for this claim's product, or nil on release, session shutdown or cancellation.
    func waitForExecution() async -> NativeWorkerExecution?
    func release()
}

final class ProductWorkerClaim: WorkerClaim {
    private typealias Wait = Task<NativeWorkerExecution?, Never>

    private let native: NativeWorkerClaim
    private let states: @Sendable () -> AsyncStream<NativeWorkerExecutionState>
    private let waits = OSAllocatedUnfairLock<[UUID: Wait]?>(initialState: [:])

    init(_ native: NativeWorkerClaim, states: @escaping @Sendable () -> AsyncStream<NativeWorkerExecutionState>) {
        self.native = native
        self.states = states
    }

    func waitForExecution() async -> NativeWorkerExecution? {
        guard !Task.isCancelled else { return nil }
        let id = UUID()
        let task = waits.withLock { waits -> Wait? in
            guard waits != nil else { return nil }
            let task = Wait { [states] in
                for await state in states() {
                    guard !Task.isCancelled else { break }
                    if case let .running(execution) = state { return execution }
                }
                return nil
            }
            waits?[id] = task
            return task
        }
        guard let task else { return nil }
        defer { waits.withLock { $0?[id] = nil } }
        return await withTaskCancellationHandler {
            await task.value
        } onCancel: {
            task.cancel()
        }
    }

    func release() {
        let pending = waits.withLock { waits in
            defer { waits = nil }
            return waits
        }
        guard let pending else { return }
        for task in pending.values { task.cancel() }
        native.release()
    }
}
