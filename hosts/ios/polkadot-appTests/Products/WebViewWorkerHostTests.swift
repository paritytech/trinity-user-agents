import Foundation
import Products
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import polkadot_app

struct WebViewWorkerHostTests {
    @Test
    func stoppingAnEarlierBootDisposesOnlyItsWebView() async throws {
        let slow = WebViewFixture()
        let replacement = WebViewFixture()
        let entered = AsyncStream<Void>.makeStream()
        let gate = AsyncStream<Void>.makeStream()
        let first = Attempt(noHandle: .init())
        let second = Attempt(noHandle: .init())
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

        let host = WebViewWorkerHost(builder: builder)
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
        let attempt = Attempt(noHandle: .init())
        let builder = StubWorkerBuilder { _ in view.runtime() }
        let host = WebViewWorkerHost(builder: builder)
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
        let attempt = Attempt(noHandle: .init())
        let builder = StubWorkerBuilder { _ in view.runtime() }
        let host = WebViewWorkerHost(builder: builder)
        let launch = host.start(attempt: attempt)

        #expect(try await attempt.nextEvent() == .failed(String(describing: JSEngineError.moduleLoadFailed)))
        launch.stop()
        try await withTimeout(.hangGuard) { await view.chainConnections.awaitClose() }
        #expect(view.engine.destroyCallCount == 1)
    }

    @Test
    func reportsABuildFailureSoTheCoreCanRetryWhileClaimed() async throws {
        struct MissingWorker: Error {}

        let attempt = Attempt(noHandle: .init())
        let builder = StubWorkerBuilder { _ in throw MissingWorker() }
        let host = WebViewWorkerHost(builder: builder)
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
        let events: AsyncStream<Attempt.Event>
        do {
            let attempt = Attempt(noHandle: .init())
            events = attempt.events.stream
            let host = WebViewWorkerHost(builder: builder)
            let launch = host.start(attempt: attempt)
            try await withTimeout(.hangGuard) { for await _ in building.stream {} }
            launch.stop()
        }

        // The startup task holds the last reference to the attempt, so its events end when it does.
        let reported = try await withTimeout(.hangGuard) { await events.first { _ in true } }
        #expect(reported == nil)
    }
}

private struct StubWorkerBuilder: TrUAPIWorkerBuilding {
    let build: @Sendable (WorkerAttempt) async throws -> TrUAPIWorkerRuntime

    func makeRuntime(attempt: WorkerAttempt) async throws -> TrUAPIWorkerRuntime {
        try await build(attempt)
    }
}

private final class Attempt: WorkerAttempt, @unchecked Sendable {
    enum Event: Equatable, Sendable {
        case started
        case failed(String)
    }

    let events = AsyncStream<Event>.makeStream()
    deinit { events.continuation.finish() }

    override func moduleStarted() -> Bool {
        events.continuation.yield(.started)
        return true
    }

    override func failed(reason: String) -> Bool {
        events.continuation.yield(.failed(reason))
        return true
    }

    func nextEvent() async throws -> Event? {
        try await withTimeout(.hangGuard) { [events] in
            var iterator = events.stream.makeAsyncIterator()
            return await iterator.next()
        }
    }
}

private struct WebViewFixture: Sendable {
    let chainConnections = MockChainConnections()
    let engine = MockJSEngine()

    func runtime() -> TrUAPIWorkerRuntime {
        TrUAPIWorkerRuntime(
            productUrl: URL(string: "https://product.invalid/worker.js")!,
            executionModel: .init(
                execution: MockProductExecution(),
                chainConnections: chainConnections,
                osPermissionAsker: OSPermissionAsker(),
                media: NativeMediaBackend(productId: try! ProductId("test.dot"))
            ),
            engineFactory: { engine }
        )
    }
}
