import Foundation
import Products
import TrUAPIHost

protocol ProductWorkerRuntimeProviding: Sendable {
    func sharedRuntime() throws -> any ProductWorkerRuntime
}

struct ProductWorkerRuntimeProvider: ProductWorkerRuntimeProviding {
    private weak var host: (any TrUAPIHostRuntimeProviding)?

    init(host: any TrUAPIHostRuntimeProviding) {
        self.host = host
    }

    func sharedRuntime() throws -> any ProductWorkerRuntime {
        guard let host else { throw CancellationError() }
        return try host.sharedRuntime()
    }
}

protocol ProductWorkerRuntime: Sendable {
    func claimWorker(productId: ProductId) -> (any WorkerClaim)?
    func workerExecutionState(productId: ProductId) -> AsyncStream<WorkerState>
    func publishWorkerRendererAction(productId: ProductId, action: HostRendererActionSubscribeItem) throws
}

extension TrUAPIHostRuntime: ProductWorkerRuntime {}

extension WorkerState {
    /// The execution to call while the worker runs.
    var execution: WorkerExecution? {
        if case let .running(execution) = self { execution } else { nil }
    }
}

extension ProductWorkerRuntime {
    /// Runs `body` on each execution the product's worker publishes, and cancels
    /// it when the worker stops running. Returns once the core stops reporting
    /// the worker, which is at session end, or when the caller is cancelled.
    func withRunningWorker(
        _ productId: ProductId,
        _ body: @escaping @Sendable (WorkerExecution) async -> Void
    ) async {
        var running: Task<Void, Never>?

        for await worker in workerExecutionState(productId: productId) {
            running?.cancel()
            await running?.value
            guard !Task.isCancelled else { return }

            running = worker.execution.map { execution in
                Task { await body(execution) }
            }
        }

        running?.cancel()
        await running?.value
    }

    /// A completed render leaves the last tree in place until the worker runs again.
    func renderFollowingWorker(
        _ productId: ProductId,
        _ request: ProductRendererRenderRequest,
        logger: LoggerProtocol,
        clock: any Clock<Duration> = ContinuousClock(),
        yield: @escaping @Sendable (RendererNode) -> Void
    ) async {
        await withRunningWorker(productId) { execution in
            await execution.renderWithRetry(request, logger: logger, clock: clock, yield: yield)
        }
    }
}

extension WorkerExecution {
    func renderWithRetry(
        _ request: ProductRendererRenderRequest,
        logger: LoggerProtocol,
        clock: any Clock<Duration>,
        yield: @Sendable (RendererNode) -> Void
    ) async {
        var attempt = 0
        while !Task.isCancelled {
            do {
                var needsFirstDraw =
                    switch request.context {
                    case .chatMessage,
                         .chatRoomFooter: true
                    default: false
                    }
                for try await node in try render(request) {
                    try Task.checkCancellation()
                    yield(node)
                    needsFirstDraw = false
                }
                if !needsFirstDraw { return }
            } catch is CancellationError {
                return
            } catch {
                logger.warning("[worker] the render of \(request.context) ended, reopening: \(error)")
            }

            try? await clock.sleep(for: reopenDelay(after: attempt))
            attempt += 1
        }
    }
}

/// How long to wait before opening a stream from the core again. Doubling from
/// a second up to half a minute: a stream that is simply slow is picked up at
/// once, and a broken one is not asked on a loop.
func reopenDelay(after attempt: Int) -> Duration {
    let doublings = min(attempt, 5)

    return min(.seconds(1) * (1 << doublings), .seconds(30))
}
