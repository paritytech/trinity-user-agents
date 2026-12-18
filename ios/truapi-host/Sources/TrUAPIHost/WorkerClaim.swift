import Foundation

public protocol WorkerClaim: Sendable {
    /// Returns the next ready execution, or nil if the claim is released, the session ends or the task is cancelled.
    func waitForExecution() async -> WorkerExecution?
    func release()
}

extension WorkerHold: WorkerClaim {
    public func waitForExecution() async -> WorkerExecution? {
        for await state in WorkerStateObserver.stream(waitForExecution(observer:)) {
            guard !Task.isCancelled else { return nil }
            if case let .running(execution) = state { return execution }
        }
        return nil
    }
}

final class WorkerStateObserver: WorkerObserver {
    private let continuation: AsyncStream<WorkerState>.Continuation

    static func stream(_ subscribe: (WorkerObserver) -> NativeSubscription?) -> AsyncStream<WorkerState> {
        AsyncStream { continuation in
            guard let subscription = subscribe(WorkerStateObserver(continuation)) else {
                continuation.finish()
                return
            }
            continuation.onTermination = { @Sendable _ in subscription.cancel() }
        }
    }

    private init(_ continuation: AsyncStream<WorkerState>.Continuation) {
        self.continuation = continuation
    }

    func finished() { continuation.finish() }

    func changed(state: WorkerState) {
        continuation.yield(state)
    }
}
