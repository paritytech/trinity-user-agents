import Foundation
import os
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
        private let runtime: OSAllocatedUnfairLock<TrUAPIWorkerRuntime?>
        private let startup: Task<Void, Never>

        init(attempt: WorkerAttempt, build: @escaping Builder) {
            let runtime = OSAllocatedUnfairLock<TrUAPIWorkerRuntime?>(initialState: nil)
            self.runtime = runtime
            startup = Task {
                do {
                    let view = try await build(attempt)
                    let accepted = runtime.withLock { runtime in
                        guard !Task.isCancelled else { return false }
                        runtime = view
                        return true
                    }
                    guard accepted else {
                        await view.dispose()
                        return
                    }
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
            let view = runtime.withLock { runtime in
                defer { runtime = nil }
                return runtime
            }
            if let view { Task { await view.dispose() } }
        }
    }
}
