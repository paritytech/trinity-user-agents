import Foundation
import Products
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import polkadot_app

private let gameProductId = try! ProductId("game.paseo")
private let pocket = RenderContext.pocketCard(cardId: "loyalty")
private let message = RenderContext.chatMessage(roomId: "room", messageId: "m1", messageType: "t")
private let footer = RenderContext.chatRoomFooter(roomId: "room", messageType: "register")

struct ProductWorkerRuntimeTests {
    @Test(arguments: [message, footer, pocket])
    func aCompletedRenderDoesNotPollTheWorker(context: RenderContext) async throws {
        let execution = MockProductExecution()
        execution.renderNodes = [.string(text: "done")]
        let request = ProductRendererRenderRequest(context: context, payload: Data())

        try await withTimeout(.hangGuard) {
            await execution.renderWithRetry(request, logger: MockLogger(), clock: ManualClock()) { _ in }
        }

        #expect(execution.renderRequests == [request])
    }

    @Test
    func anEmptyPocketRenderLeavesTheCachedFaceAlone() async throws {
        let execution = MockProductExecution()
        let request = ProductRendererRenderRequest(context: pocket, payload: Data())

        try await withTimeout(.hangGuard) {
            await execution.renderWithRetry(request, logger: MockLogger(), clock: ManualClock()) { _ in
                Issue.record("An empty render must not replace the cached face")
            }
        }

        #expect(execution.renderRequests == [request])
    }

    @Test(arguments: [message, footer])
    func anEmptyChatRenderKeepsTryingUntilItDraws(context: RenderContext) async throws {
        let execution = MockProductExecution()
        let request = ProductRendererRenderRequest(context: context, payload: Data())
        let clock = ManualClock()
        let updates = AsyncStream<RendererNode>.makeStream()

        try await withTimeout(.hangGuard) {
            async let drawing: Void = execution.renderWithRetry(request, logger: MockLogger(), clock: clock) {
                updates.continuation.yield($0)
            }
            for seconds in [1, 2, 4] {
                await clock.resumeSleep(for: .seconds(seconds))
            }
            await clock.waitForSleep(for: .seconds(8))
            execution.renderNodes = [.string(text: "ready")]
            await clock.resumeSleep(for: .seconds(8))
            await drawing
        }

        updates.continuation.finish()
        var nodes = updates.stream.makeAsyncIterator()
        #expect(await nodes.next() == .string(text: "ready"))
        #expect(await nodes.next() == nil)
        #expect(execution.renderRequests.count == 5)
    }

    @Test
    func onlyAWorkerChangeResetsTheDelayAfterRepeatedDrops() async throws {
        let workers = StubWorkerRuntime()
        let execution = MockProductExecution()
        execution.renderNodes = [.string(text: "face")]
        execution.keepsRenderStreamOpen = true
        workers.publish([gameProductId: execution])
        let clock = ManualClock()
        let request = ProductRendererRenderRequest(context: pocket, payload: Data())
        let drawing = Task {
            await workers.renderFollowingWorker(gameProductId, request, logger: MockLogger(), clock: clock) { _ in }
        }
        defer { drawing.cancel() }

        try await withTimeout(.hangGuard) {
            for seconds in [1, 2, 4, 8, 16, 30, 30] {
                await execution.awaitRenderRequest()
                let render = try #require(execution.renders.last)
                render.observer.onError(reason: "the product connection closed")
                await clock.resumeSleep(for: .seconds(seconds))
            }

            await execution.awaitRenderRequest()
            let render = try #require(execution.renders.last)
            render.observer.onError(reason: "the worker disconnected")
            await clock.waitForSleep(for: .seconds(30))

            let replacement = MockProductExecution()
            replacement.renderErrors = [ProductRuntimeError.Closed]
            workers.publish([gameProductId: replacement])
            await replacement.awaitRenderRequest()
            await clock.resumeSleep(for: .seconds(1))
            await replacement.awaitRenderRequest()
            #expect(replacement.renderRequests == [request, request])
        }
    }
}
