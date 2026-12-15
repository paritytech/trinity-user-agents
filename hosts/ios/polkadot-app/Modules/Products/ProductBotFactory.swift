import Foundation
import FoundationExt
import UIKit
import PolkadotUI
import Products
import TrUAPIHost

/// Creates ``ProductBot`` instances for a given product.
///
/// A bot is a chat seam onto the product's one worker, which
/// ``TrUAPIWorkerManager`` runs. Without running workers there is no bot.
final class ProductBotFactory {
    private let productFileProvider: ChatProductFileProviding
    private let runtimeProvider: TrUAPIHostRuntimeProviding
    private let workers: @Sendable () -> (any TrUAPIWorkerManaging)?
    private let productImages: ProductImageSources
    private let logger: LoggerProtocol

    init(
        productFileProvider: ChatProductFileProviding,
        runtimeProvider: TrUAPIHostRuntimeProviding,
        workers: @Sendable @escaping () -> (any TrUAPIWorkerManaging)?,
        productImages: ProductImageSources,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.productFileProvider = productFileProvider
        self.runtimeProvider = runtimeProvider
        self.workers = workers
        self.productImages = productImages
        self.logger = logger
    }

    func create(resolved: ResolvedProduct) -> ProductBot? {
        guard let source = chatSource(resolved) else { return nil }

        let product = resolved.product
        let description = resolved.description?.nilIfEmpty
        let images = productImages.resolver(contentId: { source.contentId })
        let resolveImage = WidgetImageResolver.cached { await images.resolve($0) }

        guard let workers = workers() else {
            logger.debug("No running workers, so no bot for \(product.id)")
            return nil
        }

        let runtime = TrUAPIChatHandler(
            productId: product.id,
            workers: workers,
            logger: logger
        )
        return ProductBot(
            product: product,
            description: description,
            runtime: runtime,
            resolveImage: resolveImage,
            makeMaterialsFace: materialsFaceMaker(productId: product.id, images: images, workers: workers),
            logger: logger
        )
    }
}

private extension ProductBotFactory {
    /// Nil where the device cannot draw Materials, which leaves every Materials node Plain.
    func materialsFaceMaker(
        productId: ProductId,
        images: ProductImageResolver,
        workers: any TrUAPIWorkerManaging
    ) -> ChatMaterialsFaceMaking? {
        guard let factory = MaterialsFaceFactory.make(runtimeProvider: runtimeProvider) else { return nil }
        let resolver = ChatMaterialsResolver(productId: productId, workers: workers)
        return { roomId, messageId, messageType in
            factory.face(
                context: .chatMessage(roomId: roomId, messageId: messageId, messageType: messageType),
                images: images,
                resolver: resolver
            )
        }
    }

    /// A bot is a chat surface, so a worker that declares `includes.chat: false`
    /// gets none. That is a valid background-only worker, and a bot for it
    /// would take a reference on a modality the product never declared.
    ///
    /// A script installed by hand through debug settings stands in for a product
    /// that has published no worker at all.
    func chatSource(_ resolved: ResolvedProduct) -> ProductWorkerSource? {
        if let published = ProductWorkerSource.published(for: resolved, serving: .chat) { return published }

        return ProductWorkerSource.installedByHand(for: resolved) {
            productFileProvider.manualScriptEntryPath(productId: $0)
        }
    }
}
