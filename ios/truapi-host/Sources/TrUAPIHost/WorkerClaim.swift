import Foundation

public protocol WorkerClaim: Sendable {
    /// Returns the next ready execution for this claim's product, or nil on session shutdown or cancellation.
    func waitForExecution() async -> WorkerExecution?
    func release()
}

final class ProductWorkerClaim: WorkerClaim {
    private let native: WorkerHold
    private let states: @Sendable () -> AsyncStream<WorkerState>

    init(_ native: WorkerHold, states: @escaping @Sendable () -> AsyncStream<WorkerState>) {
        self.native = native
        self.states = states
    }

    func waitForExecution() async -> WorkerExecution? {
        for await state in states() {
            if case let .running(execution) = state { return execution }
        }
        return nil
    }

    func release() {
        native.release()
    }
}
