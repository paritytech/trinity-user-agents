import Foundation
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

@MainActor
@Suite("ProductWidgetViewModel", .timeLimit(.minutes(1)))
struct ProductWidgetViewModelTests {
    @Test(arguments: [false, true])
    func aCachedMessageKeepsItsLastDrawAndUpdatesWhenTheWorkerReturns(replace: Bool) async throws {
        let productId = try ProductId("test.dot")
        let first = MockProductExecution()
        first.renderNodes = [.spacer(modifiers: [])]
        first.keepsRenderStreamOpen = true
        let workers = StubWorkerRuntime()
        workers.publish([productId: first])
        let runtime = TrUAPIChatHandler(
            productId: productId,
            runtimeProvider: workers,
            context: ProductWorkerContext()
        )
        let viewModel = ProductWidgetViewModel(
            roomId: "room",
            messageId: "m1",
            messageType: "t",
            messageData: Data(),
            runtime: runtime,
            logger: Logger.shared
        )
        await first.awaitRenderRequest()
        try await waitUntil { viewModel.node != nil }

        workers.publish([:])
        var cancellation = first.renders[0].cancellation.makeAsyncIterator()
        try #require(await cancellation.next())
        #expect(viewModel.node != nil)

        let ready = replace ? MockProductExecution() : first
        ready.renderNodes = [
            .text(
                modifiers: [],
                props: TextProps(style: nil, color: nil),
                children: [.string(text: "back")]
            )
        ]
        workers.publish([productId: ready])
        try await waitUntil {
            guard case let .text(props)? = viewModel.node?.content else { return false }
            return props.text == "back"
        }
        #expect(ready.renderRequests.count == (replace ? 1 : 2))
        #expect(workers.references.acquired.isEmpty)

        await runtime.dispose()
        await viewModel.renderTask?.value
    }

    @Test func releasingAWidgetCancelsItsSubscription() async throws {
        let updates = AsyncThrowingStream<ChatRendererOutput, Error>.makeStream()
        defer { updates.continuation.finish() }
        var widget: ProductWidgetViewModel? = ProductWidgetViewModel(
            messageId: "m1",
            render: { updates.stream },
            logger: Logger.shared
        )
        let task = try #require(widget?.renderTask)
        updates.continuation.yield(.native(.spacer(modifiers: [])))
        try await waitUntil { widget?.node != nil }

        widget = nil

        try await waitUntil { task.isCancelled }
    }
}
