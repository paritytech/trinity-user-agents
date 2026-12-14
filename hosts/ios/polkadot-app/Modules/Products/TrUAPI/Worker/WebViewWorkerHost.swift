import Foundation
import TrUAPIHost

final class WebViewWorkerHost: WorkerEngine, Sendable {
    typealias Builder = @Sendable (WorkerAttempt) async throws -> TrUAPIWorkerRuntime

    private let build: Builder

    init(build: @escaping Builder) {
        self.build = build
    }

    func start(attempt: WorkerAttempt) -> any WorkerLaunch {
        Launch(attempt: attempt, build: build)
    }

    private final class Launch: WorkerLaunch, Sendable {
        private let building: Task<TrUAPIWorkerRuntime, Error>
        private let startup: Task<Void, Never>

        init(attempt: WorkerAttempt, build: @escaping Builder) {
            let building = Task { try await build(attempt) }
            self.building = building
            startup = Task {
                do {
                    let view = try await building.value
                    try Task.checkCancellation()
                    try await view.start { _ = attempt.failed(reason: "WebView process terminated") }
                    _ = attempt.moduleStarted()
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
