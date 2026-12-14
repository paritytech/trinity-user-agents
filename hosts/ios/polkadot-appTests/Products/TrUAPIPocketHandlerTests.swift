import Products
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import polkadot_app

private let gameProductId = try! ProductId("game.paseo")

struct TrUAPIPocketHandlerTests {
    /// A worker that restarts is a new execution, and the card has to draw from
    /// it rather than stay on the stream of the one that went away.
    @Test
    func opensARenderOnTheExecutionThatReplacesTheWorker() async throws {
        let workers = StubWorkerRuntime()
        let first = MockProductExecution()
        first.keepsRenderStreamOpen = true
        workers.publish([gameProductId: first])
        let streams = try TrUAPIPocketHandler(productId: gameProductId, runtime: workers)
        defer { streams.dispose() }

        let drawing = Task { for try await _ in streams.renderFaces(for: loyalty) {} }
        defer { drawing.cancel() }

        try await withTimeout(.hangGuard) { await first.awaitRenderRequest() }
        let original = try #require(first.renders.first)

        let replacement = MockProductExecution()
        replacement.keepsRenderStreamOpen = true
        workers.publish([:])
        try await withTimeout(.hangGuard) {
            var cancellation = original.cancellation.makeAsyncIterator()
            try #require(await cancellation.next())
        }
        workers.publish([gameProductId: replacement])
        try await withTimeout(.hangGuard) { await replacement.awaitRenderRequest() }

        #expect(first.renderRequests.count == 1)
        #expect(workers.references.acquired == [gameProductId])
        #expect(workers.references.releaseCounts == [0])
    }
}

private let loyalty = PocketCardKey(productId: gameProductId, cardId: PocketCardId(value: "loyalty"))
