import Foundation
import GPURendering
import Materials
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

    /// The card's Materials follow the tree it draws, so a render that skipped the face would leave every
    /// `Materials` node Plain.
    @Test func aTreeWithMaterialsIsHandedToTheMaterialsFace() async throws {
        // Given
        let resolver = RecordingMaterialsResolver()
        let tree = RendererNode.materials(props: MaterialsProps(layers: [], bleed: 0), children: [])
        let viewModel = try makeViewModel(drawing: [tree], resolver: resolver)

        // When
        await viewModel.renderTask?.value

        // Then
        #expect(resolver.trees == [tree])
    }

    /// Most cards hold no Materials and no Touch node, and a face for one would open a core resolution per message
    /// for nothing.
    @Test func aTreeWithoutMaterialsOrTouchMakesNoFace() async throws {
        // Given
        let resolver = RecordingMaterialsResolver()
        let viewModel = try makeViewModel(drawing: [.spacer(modifiers: [])], resolver: resolver)

        // When
        await viewModel.renderTask?.value

        // Then
        #expect(viewModel.materialsFace == nil)
        #expect(resolver.trees.isEmpty)
    }

    /// A card that gains Touch with no Materials still needs a face: the face keeps the state of its Touch nodes.
    @Test func aTreeWithTouchIsHandedToTheMaterialsFace() async throws {
        // Given
        let resolver = RecordingMaterialsResolver()
        let touch = TouchProps(drag: .horizontal, trail: nil, triggers: [], replay: nil)
        let tree = RendererNode.touch(props: touch, children: [])
        let viewModel = try makeViewModel(drawing: [tree], resolver: resolver)

        // When
        await viewModel.renderTask?.value

        // Then
        #expect(resolver.trees == [tree])
    }

    /// A card may gain Materials on a later update, and its face is made then. Every tree after that goes to the
    /// face, even one with no Materials, so the resolution of the earlier tree ends instead of drawing stale nodes.
    @Test func treesFromTheFirstWithMaterialsReachTheFace() async throws {
        // Given
        let resolver = RecordingMaterialsResolver()
        let plain = RendererNode.spacer(modifiers: [])
        let materials = RendererNode.materials(props: MaterialsProps(layers: [], bleed: 0), children: [])
        let viewModel = try makeViewModel(drawing: [plain, materials, plain], resolver: resolver)

        // When
        await viewModel.renderTask?.value

        // Then
        #expect(viewModel.materialsFace != nil)
        #expect(resolver.trees == [materials, plain])
    }
}

private extension ProductWidgetViewModelTests {
    func makeViewModel(
        drawing trees: [RendererNode],
        resolver: RecordingMaterialsResolver
    ) throws -> ProductWidgetViewModel {
        let gpuContext = try #require(GPUContext.shared)
        let noiseCache = try #require(MaterialNoiseCache.shared)
        return ProductWidgetViewModel(
            messageId: "m1",
            render: {
                AsyncThrowingStream { continuation in
                    trees.forEach { continuation.yield(.native($0)) }
                    continuation.finish()
                }
            },
            logger: Logger.shared,
            makeMaterialsFace: {
                MaterialsFace(
                    context: .chatMessage(roomId: "room", messageId: "m1", messageType: "t"),
                    resolver: resolver,
                    gpuContext: gpuContext,
                    imageLoader: NoMaterialImages(),
                    textureCache: MaterialTextureCache(),
                    noiseCache: noiseCache,
                    logger: StubLogger(),
                    baseScheduler: .shared
                )
            }
        )
    }
}
