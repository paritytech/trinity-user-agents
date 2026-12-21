import Foundation
import TrUAPIHost

/// One product's worker, in whichever engine runs it.
protocol TrUAPIWorkerRunning: Sendable {
    /// Reports on `attempt` what the core does not see for itself.
    func start(attempt: WorkerAttempt) async throws
    func dispose() async
}

protocol TrUAPIWorkerBuilding: Sendable {
    func makeRuntime(attempt: WorkerAttempt) async throws -> any TrUAPIWorkerRunning
}

final class ProductWorkerHost: WorkerEngine, Sendable {
    private let builder: any TrUAPIWorkerBuilding

    init(builder: any TrUAPIWorkerBuilding) {
        self.builder = builder
    }

    func start(attempt: WorkerAttempt) -> any WorkerLaunch {
        Launch(attempt: attempt, builder: builder)
    }

    private final class Launch: WorkerLaunch, Sendable {
        private let building: Task<any TrUAPIWorkerRunning, Error>
        private let startup: Task<Void, Never>

        init(attempt: WorkerAttempt, builder: any TrUAPIWorkerBuilding) {
            let building = Task { try await builder.makeRuntime(attempt: attempt) }
            self.building = building
            startup = Task {
                do {
                    let runtime = try await building.value
                    try Task.checkCancellation()
                    try await runtime.start(attempt: attempt)
                } catch {
                    guard !Task.isCancelled else { return }
                    _ = attempt.failed(reason: String(describing: error))
                }
            }
        }

        func stop() {
            startup.cancel()
            building.cancel()
            Task { [building] in await (try? building.value)?.dispose() }
        }
    }
}
