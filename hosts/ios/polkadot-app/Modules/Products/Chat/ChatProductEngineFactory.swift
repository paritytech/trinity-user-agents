import struct TrUAPIHost.ProductId
import func TrUAPIHost.productContentScheme
import Foundation
import UIKit
import Products

enum ChatProductEngineFactoryError: Error {
    case invalidProductUrl(productId: ProductId)
}

/// Scheme-handler + WKWebView engine assembly for a product's worker.
enum ChatProductEngineFactory {
    struct EngineContext {
        let productUrl: URL
        let engineFactory: @Sendable () -> JSEngineProtocol
    }

    static func makeContext(
        source: ProductWorkerSource,
        productFileProvider: any ProductFileProviding,
        logger: LoggerProtocol
    ) throws -> EngineContext {
        let schemeHandler = ProductScriptSchemeHandler(
            productId: source.contentId,
            entryRelativePath: source.entryRelativePath,
            productFileProvider: productFileProvider
        )

        guard let baseURL = schemeHandler.getBaseUrl(),
              let productUrl = schemeHandler.getProductUrl() else {
            throw ChatProductEngineFactoryError.invalidProductUrl(productId: source.contentId)
        }

        let engineFactory: @Sendable () -> JSEngineProtocol = { [logger] in
            WKWebViewJSEngine(
                engineBaseUrl: baseURL,
                scriptHandlers: [
                    JSEngineLogger(logger: logger)
                ],
                hostWindowProvider: { UIWindow.keyWindow },
                urlSchemeHandlers: [
                    productContentScheme(): schemeHandler
                ],
                settings: WKWebViewJSEngineSettings(
                    websiteDataStoreProvider: { StackStorage.current.websiteDataStore },
                    applicationNameForUserAgent: ProductUserAgent.applicationName
                ),
                logger: logger
            )
        }

        return EngineContext(productUrl: productUrl, engineFactory: engineFactory)
    }
}
