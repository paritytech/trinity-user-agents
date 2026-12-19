import Foundation
import FoundationExt
import UIKit
import PolkadotUI
import Products

/// Creates ``ProductBot`` instances for a given product.
///
/// A bot binds Chat to the product's worker for the active dashboard session.
final class ProductBotFactory {
    private let productFileProvider: ChatProductFileProviding
    private let runtimeProvider: any ProductWorkerRuntimeProviding
    private let contexts: ProductWorkerContexts
    private let productImages: ProductImageSources
    private let logger: LoggerProtocol

    init(
        productFileProvider: ChatProductFileProviding,
        runtimeProvider: any ProductWorkerRuntimeProviding,
        contexts: ProductWorkerContexts,
        productImages: ProductImageSources,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.productFileProvider = productFileProvider
        self.runtimeProvider = runtimeProvider
        self.contexts = contexts
        self.productImages = productImages
        self.logger = logger
    }

    func create(resolved: ResolvedProduct) -> ProductBot? {
        let installed = productFileProvider.manualScriptEntryPath(productId: resolved.id)
        guard let contentId = resolved.chatWorkerContentId(installedEntrypoint: installed) else { return nil }

        let product = resolved.product
        let description = resolved.description?.nilIfEmpty
        let images = productImages.resolver(contentId: { contentId })
        let resolveImage = WidgetImageResolver.cached { await images.resolve($0) }

        let handler = TrUAPIChatHandler(
            productId: product.id,
            runtimeProvider: runtimeProvider,
            context: contexts.context(for: product.id),
            logger: logger
        )
        return ProductBot(
            product: product,
            description: description,
            runtime: handler,
            resolveImage: resolveImage,
            logger: logger
        )
    }
}
