import Foundation
import TrUAPIHost

protocol TrUAPIWorkerBuilding: Sendable {
    func makeRuntime(attempt: WorkerAttempt) async throws -> TrUAPIWorkerRuntime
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
        private let building: Task<TrUAPIWorkerRuntime, Error>
        private let startup: Task<Void, Never>

        init(attempt: WorkerAttempt, builder: any TrUAPIWorkerBuilding) {
            let building = Task { try await builder.makeRuntime(attempt: attempt) }
            self.building = building
            startup = Task {
                do {
                    let runtime = try await building.value
                    try Task.checkCancellation()
                    try await runtime.start(
                        onEngineLost: { _ = attempt.failed(reason: "WebView process terminated") },
                        onModuleStarted: { _ = attempt.moduleStarted() }
                    )
                } catch {
                    guard !Task.isCancelled else { return }
                    _ = attempt.failed(reason: String(describing: error))
                }
            }
        }

        func stop() {
            startup.cancel()
            building.cancel()
            Task { [building] in try? await building.value.dispose() }
        }
    }
}
