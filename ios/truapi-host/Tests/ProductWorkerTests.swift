import Foundation
import Testing
@testable import TrUAPIHost

struct ProductWorkerTests {
    @Test(.timeLimit(.minutes(1)))
    func chatReleasesOnlyItsOwnClaimWhilePocketKeepsUsingTheWorker() async throws {
        let host = RecordingWebViews()
        let runtime = try makeRuntime(host)
        defer { runtime.shutdownProductWorkers() }
        let product = try ProductId("worker.testnet")
        var starts = host.starts.stream.makeAsyncIterator()
        var stops = host.stops.stream.makeAsyncIterator()

        let chat = runtime.claimWorker(productId: product)
        let pocket = runtime.claimWorker(productId: product)
        let attempt = try #require(await starts.next())
        let owner = try attempt.openExecution(bridge: StubHostBridge())
        let socket = try connect(owner)
        defer { socket.cancel(with: .normalClosure, reason: nil) }
        #expect(attempt.moduleStarted())
        let execution = try #require(await pocket.waitForExecution())
        let render = try execution.render(ProductRendererRenderRequest(context: .pocketCard(cardId: "live"), payload: Data()))
        chat.release()
        #expect(await chat.waitForExecution() == nil)
        try execution.publishRendererAction(item: HostRendererActionSubscribeItem(
            context: .pocketCard(cardId: "live"), actionId: "tap", payload: Data()
        ))
        withExtendedLifetime(render) { pocket.release() }
        #expect(await stops.next() === attempt)
        var states = runtime.workerExecutionState(productId: product).makeAsyncIterator()
        guard case .idle? = await states.next() else {
            Issue.record("Releasing the last claim must return the worker to idle")
            return
        }
    }

    @Test(.timeLimit(.minutes(1)))
    func releasingAPendingClaimEndsItsWaitWhileAnotherClaimKeepsTheWorker() async throws {
        let runtime = try makeRuntime(NoWorkers())
        defer { runtime.shutdownProductWorkers() }
        let product = try ProductId("worker.testnet")
        let first = runtime.claimWorker(productId: product)
        let second = runtime.claimWorker(productId: product)
        defer { second.release() }

        async let execution = first.waitForExecution()
        first.release()
        #expect(await execution == nil)
    }

    private func connect(_ owner: TrUAPIProductExecution) throws -> URLSessionWebSocketTask {
        let endpoint = try owner.startWsBridge()
        let url = try #require(URL(string: "ws://127.0.0.1:\(endpoint.port)/?t=\(endpoint.token)"))
        let socket = URLSession.shared.webSocketTask(with: url)
        socket.resume()
        return socket
    }

    private func makeRuntime(_ host: any WorkerEngine) throws -> TrUAPIHostRuntime {
        try TrUAPIHostRuntime(
            bridge: StubHostBridge(),
            runtimeConfig: HostRuntimeConfig(
                hostName: "worker-test", stack: previewnetStack(), databaseDirectory: temporaryDatabaseDirectory()
            ),
            workerEngine: host
        )
    }
}

private final class RecordingWebViews: WorkerEngine, Sendable {
    let starts = AsyncStream<WorkerAttempt>.makeStream()
    let stops = AsyncStream<WorkerAttempt>.makeStream()

    func start(attempt: WorkerAttempt) -> any WorkerLaunch {
        starts.continuation.yield(attempt)
        return Launch(attempt: attempt, stops: stops.continuation)
    }

    private final class Launch: WorkerLaunch {
        let attempt: WorkerAttempt
        let stops: AsyncStream<WorkerAttempt>.Continuation

        init(attempt: WorkerAttempt, stops: AsyncStream<WorkerAttempt>.Continuation) {
            self.attempt = attempt
            self.stops = stops
        }

        func stop() { stops.yield(attempt) }
    }
}
