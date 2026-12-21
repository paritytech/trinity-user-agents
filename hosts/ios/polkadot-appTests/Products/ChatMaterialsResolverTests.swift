import Foundation
import Materials
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

/// A chat card resolves through the product's own running execution, which publishes a node that falls back to Plain
/// to the product. Without that execution the face draws every node Plain, so the resolver must refuse.
struct ChatMaterialsResolverTests {
    @Test func noRunningExecutionRefusesToResolve() throws {
        // Given
        let resolver = try ChatMaterialsResolver(productId: chatProduct(), workers: StubWorkerManager())

        // Then
        #expect(throws: ChatMaterialsResolver.ResolveError.self) {
            try resolver.resolveMaterials(tree: tree, context: chatContext, floatFilterable: true)
        }
    }

    @Test func anExecutionTheCoreDidNotStartRefusesToResolve() throws {
        // Given
        let workers = StubWorkerManager()
        let product = try chatProduct()
        workers.publish([product: MockProductExecution()])
        let resolver = ChatMaterialsResolver(productId: product, workers: workers)

        // Then
        #expect(throws: ChatMaterialsResolver.ResolveError.self) {
            try resolver.resolveMaterials(tree: tree, context: chatContext, floatFilterable: true)
        }
    }
}

private func chatProduct() throws -> ProductId {
    try ProductId("test.dot")
}

private let tree = RendererNode.spacer(modifiers: [])
private let chatContext = RenderContext.chatMessage(roomId: "room", messageId: "m1", messageType: "t")
