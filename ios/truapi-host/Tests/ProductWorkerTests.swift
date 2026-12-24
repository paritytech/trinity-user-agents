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

        let chat = try #require(runtime.claimWorker(productId: product))
        let pocket = try #require(runtime.claimWorker(productId: product))
        let attempt = try #require(await starts.next())
        let owner = try attempt.openExecution(bridge: StubHostBridge())
        let socket = try connect(owner)
        defer { socket.cancel(with: .normalClosure, reason: nil) }
        #expect(attempt.moduleStarted())
        try await handshake(socket, codecVersion: 4)
        var waiting = runtime.workerExecutionState(productId: product).makeAsyncIterator()
        guard case .pending? = await waiting.next() else {
            Issue.record("An incompatible handshake must leave the worker pending")
            return
        }
        let cancelled = Task { await pocket.waitForExecution() }
        cancelled.cancel()
        #expect(await cancelled.value == nil)
        async let waitingChat = chat.waitForExecution()
        chat.release()
        try await handshake(socket, codecVersion: 3)
        #expect(await waitingChat == nil)
        #expect(await chat.waitForExecution() == nil)
        let execution = try #require(await pocket.waitForExecution())
        let materials = try runtime.resolveMaterials(
            for: execution, tree: .spacer(modifiers: []), context: .pocketCard(cardId: "live"), floatFilterable: false
        )
        materials.cancel()
        let render = try execution.render(ProductRendererRenderRequest(context: .pocketCard(cardId: "live"), payload: Data()))
        chat.release()
        try runtime.publishWorkerRendererAction(productId: product, action: HostRendererActionSubscribeItem(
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
    func nativeWorkerRendersAndReleasesItsHostResourcesWithTheLastClaim() async throws {
        let host = InstalledWorkerHost()
        let runtime = try makeRuntime(nativeWorkerEngine(host: host))
        defer { runtime.shutdownProductWorkers() }
        let product = try ProductId("worker.testnet")
        let claim = try #require(runtime.claimWorker(productId: product))
        let execution = try #require(await claim.waitForExecution())
        let request = ProductRendererRenderRequest(context: .pocketCard(cardId: "live"), payload: Data())
        let node = try await execution.render(request).first { _ in true }
        #expect(node == .string(text: "ready"))

        claim.release()
        #expect(await host.stopped.stream.first { _ in true } == product)
    }

    @Test(.timeLimit(.minutes(1)))
    func aPendingWaitEndsWhenTheSessionEnds() async throws {
        let runtime = try makeRuntime(NoWorkers())
        let product = try ProductId("worker.testnet")
        let claim = try #require(runtime.claimWorker(productId: product))
        defer { claim.release() }

        async let execution = claim.waitForExecution()
        runtime.shutdownProductWorkers()
        #expect(await execution == nil)
    }

    @Test
    func unservedProductGetsNoClaim() throws {
        let runtime = try makeRuntime(NoWorkers())
        defer { runtime.shutdownProductWorkers() }
        let product = try ProductId("worker.dot")
        #expect(runtime.claimWorker(productId: product) == nil)
    }

    private func handshake(_ socket: URLSessionWebSocketTask, codecVersion: UInt8) async throws {
        // SCALE request "h", system.handshake, V1 with the product's wire codec version.
        try await socket.send(.data(Data([0x04, 0x68, 0x01, 0x00, 0x00, 0x00, codecVersion])))
        _ = try await socket.receive()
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
                hostName: "worker-test", stack: previewnetStack(), databaseDirectory: temporaryDatabaseDirectory(),
                installationStatus: .active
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

private final class InstalledWorkerHost: WorkerHost {
    let stopped = AsyncStream<ProductId>.makeStream()

    func prepare(attempt: WorkerAttempt) async throws -> WorkerEnvironment {
        let owner = try attempt.openExecution(bridge: StubHostBridge())
        let module = """
        await Promise.resolve();
        truapi.renderer.onRender((request, send) => {
            send({ tag: "String", value: { text: "ready" } });
        });
        """
        return try owner.workerEnvironment(source: .installed(source: Data(module.utf8))) { [stopped] in
            stopped.continuation.yield(attempt.productId())
        }
    }
}
