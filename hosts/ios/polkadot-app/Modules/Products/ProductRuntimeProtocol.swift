import Foundation
import Products
import TrUAPIHost
import UIKitExt

/// A product runtime: boots a JS environment for one product and owns its
/// lifecycle.
///
/// Ownership contract: the reference holder MUST call `dispose()` before
/// releasing a started runtime — there is no deinit safety net. Holders
/// guarantee it from their own deinit (`Task { await runtime.dispose() }`),
/// which the `Sendable` bound makes legal.
protocol ProductRuntimeProtocol: AnyObject, Sendable {
    func dispose() async
}

/// One rendered widget update: the typed renderer tree the core produced.
enum ChatRendererOutput: Sendable {
    case native(RendererNode)
}

/// Chat-environment runtime surface consumed by ProductBot.
protocol ChatRuntimeProtocol: ProductRuntimeProtocol {
    func start(messagingSupport: ProductChatBinding) async throws
    func onUserMessage(text: String, roomId: String?) async throws
    func renderMessage(roomId: String?, messageId: String, messageType: String, messageData: Data) async
        -> AsyncThrowingStream<ChatRendererOutput, Error>
    func dispatchEvent(
        roomId: String?,
        messageId: String,
        messageType: String?,
        actionId: String,
        payload: String?
    ) async
    @MainActor func attach(presentationView: ControllerBackedProtocol)
}

enum RuntimeProductResolution {
    case dotNs(ProductContent)
    /// Only a direct URL whose label resolves carries a product.
    case unserved(ResolvedProduct?)

    var product: ResolvedProduct? {
        switch self {
        case let .dotNs(content): content.resolved
        case let .unserved(product): product
        }
    }

    var content: ProductContent? {
        switch self {
        case let .dotNs(content): content
        case .unserved: nil
        }
    }
}

struct SPARuntimeStart {
    let url: URL
    let resolution: RuntimeProductResolution
}

protocol SPARuntimeProtocol: ProductRuntimeProtocol {
    func start(
        with engine: JSEngineProtocol,
        onPhase: @escaping ProductLoadPhaseHandler
    ) async throws -> SPARuntimeStart
    /// Stays on the served kind; returns the content served after the call.
    func useLatestBuild() async throws -> ProductContent?
}

/// Creation also anchors the context's routers to the presentation view the
/// factory received, so a created runtime can prompt immediately.
protocol SPARuntimeFactoryProtocol: AnyObject {
    @MainActor func createRuntime(for productId: ProductId) async throws -> SPARuntimeProtocol
}
