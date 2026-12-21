import Foundation
import Products
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import polkadot_app

struct ProductWorkerHostTests {
    @Test
    func stoppingAnEarlierBootDisposesOnlyItsWebView() async throws {
        let slow = WebViewFixture()
        let replacement = WebViewFixture()
        let entered = AsyncStream<Void>.makeStream()
        let gate = AsyncStream<Void>.makeStream()
        let first = RecordingWorkerAttempt(noHandle: .init())
        let second = RecordingWorkerAttempt(noHandle: .init())
        let builder = StubWorkerBuilder { attempt in
            if attempt === first {
                entered.continuation.finish()
                // Waiting on another task models a fetch that ignores its caller's cancellation.
                let fetch = Task { for await _ in gate.stream {} }
                await fetch.value
                return slow.runtime()
            }
            return replacement.runtime()
        }

        let host = ProductWorkerHost(builder: builder)
        let firstLaunch = host.start(attempt: first)
        try await withTimeout(.hangGuard) { for await _ in entered.stream {} }
        firstLaunch.stop()
        let secondLaunch = host.start(attempt: second)
        #expect(try await second.nextEvent() == .started)
        gate.continuation.finish()
        try await withTimeout(.hangGuard) { await slow.chainConnections.awaitClose() }

        first.events.continuation.finish()
        #expect(try await first.nextEvent() == nil)
        #expect(slow.engine.evaluatedScripts.isEmpty)
        #expect(replacement.chainConnections.closeAllCallCount == 0)
        secondLaunch.stop()
        try await withTimeout(.hangGuard) { await replacement.chainConnections.awaitClose() }
        #expect(replacement.engine.destroyCallCount == 1)
    }

    @Test
    func aLostWebProcessReportsItsOwnAttempt() async throws {
        let view = WebViewFixture()
        let attempt = RecordingWorkerAttempt(noHandle: .init())
        let builder = StubWorkerBuilder { _ in view.runtime() }
        let host = ProductWorkerHost(builder: builder)
        let launch = host.start(attempt: attempt)
        #expect(try await attempt.nextEvent() == .started)

        view.engine.terminate()
        #expect(try await attempt.nextEvent() == .failed("WebView process terminated"))
        launch.stop()
        try await withTimeout(.hangGuard) { await view.chainConnections.awaitClose() }
        #expect(view.engine.destroyCallCount == 1)
    }

    @Test
    func reportsAModuleLoadErrorBeforeAcknowledgingStartup() async throws {
        let view = WebViewFixture()
        view.engine.moduleLoadFails = true
        let attempt = RecordingWorkerAttempt(noHandle: .init())
        let builder = StubWorkerBuilder { _ in view.runtime() }
        let host = ProductWorkerHost(builder: builder)
        let launch = host.start(attempt: attempt)

        #expect(try await attempt.nextEvent() == .failed(String(describing: JSEngineError.moduleLoadFailed)))
        launch.stop()
        try await withTimeout(.hangGuard) { await view.chainConnections.awaitClose() }
        #expect(view.engine.destroyCallCount == 1)
    }

    @Test
    func reportsABuildFailureSoTheCoreCanRetryWhileClaimed() async throws {
        struct MissingWorker: Error {}

        let attempt = RecordingWorkerAttempt(noHandle: .init())
        let builder = StubWorkerBuilder { _ in throw MissingWorker() }
        let host = ProductWorkerHost(builder: builder)
        let launch = host.start(attempt: attempt)
        #expect(try await attempt.nextEvent() == .failed(String(describing: MissingWorker())))
        launch.stop()
    }

    /// A cancelled startup is one the core stopped itself. Nothing failed, so a failure report
    /// would blame the worker for the core's own stop.
    @Test
    func aStartupTheCoreStoppedReportsNoFailure() async throws {
        let building = AsyncStream<Void>.makeStream()
        let fetch = AsyncStream<Void>.makeStream()
        let builder = StubWorkerBuilder { _ in
            building.continuation.finish()
            // Waiting on the stream itself models a fetch that ends when its caller is cancelled.
            for await _ in fetch.stream {}
            throw CancellationError()
        }
        let events: AsyncStream<RecordingWorkerAttempt.Event>
        do {
            let attempt = RecordingWorkerAttempt(noHandle: .init())
            events = attempt.events.stream
            let host = ProductWorkerHost(builder: builder)
            let launch = host.start(attempt: attempt)
            try await withTimeout(.hangGuard) { for await _ in building.stream {} }
            launch.stop()
        }

        // The startup task holds the last reference to the attempt, so its events end when it does.
        let reported = try await withTimeout(.hangGuard) { await events.first { _ in true } }
        #expect(reported == nil)
    }

    /// The core loads modules only from the folder it is given, so the worker's own
    /// archive and entry are what has to reach it, and the launch the core returned
    /// is the only handle that stops the script.
    @Test
    func runsAScriptWorkerInTheCoreUntilTheLaunchStops() async throws {
        let worker = CoreWorkerFixture()
        let attempt = RecordingWorkerAttempt(noHandle: .init())
        let host = ProductWorkerHost(builder: StubWorkerBuilder { _ in worker.runtime() })

        let launch = host.start(attempt: attempt)
        try await withTimeout(.hangGuard) { await worker.execution.awaitScriptRun() }
        #expect(worker.execution.scriptRuns == [worker.script])
        #expect(worker.execution.scriptLaunch.stopCallCount == 0)

        launch.stop()
        try await withTimeout(.hangGuard) { await worker.chainConnections.awaitClose() }
        #expect(worker.execution.scriptLaunch.stopCallCount == 1)
    }

    /// A worker the core stopped while its archive was still being fetched must not
    /// start afterwards, because nothing would ever stop that script.
    @Test
    func aScriptWorkerTheCoreStoppedDuringItsFetchNeverRuns() async throws {
        let worker = CoreWorkerFixture()
        let entered = AsyncStream<Void>.makeStream()
        let gate = AsyncStream<Void>.makeStream()
        let attempt = RecordingWorkerAttempt(noHandle: .init())
        let host = ProductWorkerHost(builder: StubWorkerBuilder { _ in
            entered.continuation.finish()
            // Waiting on another task models a fetch that ignores its caller's cancellation.
            let fetch = Task { for await _ in gate.stream {} }
            await fetch.value
            return worker.runtime()
        })

        let launch = host.start(attempt: attempt)
        try await withTimeout(.hangGuard) { for await _ in entered.stream {} }
        launch.stop()
        gate.continuation.finish()
        try await withTimeout(.hangGuard) { await worker.chainConnections.awaitClose() }

        #expect(worker.execution.scriptRuns.isEmpty)
        attempt.events.continuation.finish()
        #expect(try await attempt.nextEvent() == nil)
    }
}

private struct StubWorkerBuilder: TrUAPIWorkerBuilding {
    let build: @Sendable (WorkerAttempt) async throws -> any TrUAPIWorkerRunning

    func makeRuntime(attempt: WorkerAttempt) async throws -> any TrUAPIWorkerRunning {
        try await build(attempt)
    }
}

private struct WebViewFixture: Sendable {
    let chainConnections = MockChainConnections()
    let engine = MockJSEngine()

    func runtime() -> WebViewWorkerRuntime {
        WebViewWorkerRuntime(
            productUrl: URL(string: "https://product.invalid/worker.js")!,
            executionModel: .init(
                execution: MockProductExecution(),
                chainConnections: chainConnections,
                osPermissionAsker: OSPermissionAsker()
            ),
            engineFactory: { engine }
        )
    }
}

private struct CoreWorkerFixture: Sendable {
    let script = ProductWorkerScript(folder: URL(fileURLWithPath: "/tmp/worker-archive"), entry: "worker.js")
    let execution = MockProductExecution()
    let chainConnections = MockChainConnections()

    func runtime() -> CoreWorkerRuntime {
        CoreWorkerRuntime(
            script: script,
            executionModel: .init(
                execution: execution,
                chainConnections: chainConnections,
                osPermissionAsker: OSPermissionAsker()
            )
        )
    }
}
