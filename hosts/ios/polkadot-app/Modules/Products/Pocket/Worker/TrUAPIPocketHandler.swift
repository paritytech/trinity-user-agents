import Foundation
import Products
import TrUAPIHost

/// The live side of a face: the product's render stream, and the actions going
/// back to it.
protocol PocketFaceStreaming: Sendable {
    /// Faces the product draws for `key`, each replacing the last. The stream
    /// stays silent while the worker is unavailable.
    func renderFaces(for key: PocketCardKey) -> AsyncThrowingStream<RendererNode, Error>

    func send(action: String, payload: Data, for key: PocketCardKey)
}

/// The Pocket half of one product's worker: the faces it draws for the cards
/// the user holds, and the presses going back to it.
///
/// Started by ``ProductPocketService`` while the user holds at least one of
/// this product's cards, which is what asks for the worker. One handler serves
/// every card its product draws, so three of them on screen run one worker.
final class TrUAPIPocketHandler: PocketFaceStreaming, Sendable {
    let productId: ProductId
    private let runtime: any ProductWorkerRuntime
    private let claim: any WorkerClaim
    private let logger: LoggerProtocol

    init(
        productId: ProductId,
        runtime: any ProductWorkerRuntime,
        logger: LoggerProtocol = Logger.shared
    ) throws {
        guard let claim = runtime.claimWorker(productId: productId) else { throw ProductRuntimeError.Unsupported }

        self.productId = productId
        self.runtime = runtime
        self.claim = claim
        self.logger = logger
    }

    func dispose() {
        claim.release()
    }

    func renderFaces(for key: PocketCardKey) -> AsyncThrowingStream<RendererNode, Error> {
        let request = ProductRendererRenderRequest(context: .pocketCard(cardId: key.cardId.value), payload: Data())
        return AsyncThrowingStream { continuation in
            let task = Task { [runtime, productId, logger] in
                await runtime.renderFollowingWorker(productId, request, logger: logger) { continuation.yield($0) }
                continuation.finish()
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func send(action: String, payload: Data, for key: PocketCardKey) {
        do {
            try runtime.publishWorkerRendererAction(
                productId: productId,
                action: HostRendererActionSubscribeItem(
                    context: .pocketCard(cardId: key.cardId.value),
                    actionId: action,
                    payload: payload
                )
            )
        } catch {
            logger.error("[pocket] action '\(action)' for \(key.cardId.value) was not delivered: \(error)")
        }
    }
}
