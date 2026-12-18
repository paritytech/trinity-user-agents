import Foundation
import BulletinChain
@preconcurrency import Products
import Keystore_iOS
import TrUAPIHost

enum TrUAPIWorkerError: Error, CustomStringConvertible {
    case noWorker(ProductId)

    var description: String {
        switch self {
        case let .noWorker(productId): "\(productId) publishes no worker"
        }
    }
}

/// Assembles one product's worker: its archive, its Worker execution, and the
/// headless engine its entry module runs in.
actor TrUAPIWorkerBuilder: TrUAPIWorkerBuilding {
    private let contentLoader: any ProductContentLoading
    private let dotNsResolver: any DotNsResolverProtocol
    private let productFileProvider: any ChatProductFileProviding
    private let contexts: ProductWorkerContexts
    private let services: ProductExecutionServices

    init(
        contentLoader: any ProductContentLoading,
        dotNsResolver: any DotNsResolverProtocol,
        productFileProvider: any ChatProductFileProviding,
        contexts: ProductWorkerContexts,
        services: ProductExecutionServices
    ) {
        self.contentLoader = contentLoader
        self.dotNsResolver = dotNsResolver
        self.productFileProvider = productFileProvider
        self.contexts = contexts
        self.services = services
    }

    func makeRuntime(attempt: WorkerAttempt) async throws -> TrUAPIWorkerRuntime {
        let quickJs = SettingsManager.shared.value(for: .quickJsWorkersEnabled)
        let productId = attempt.productId()
        let source = try await workerSource(for: productId)
        let context = contexts.context(for: productId)

        let engine = try ChatProductEngineFactory.makeContext(
            source: source,
            productFileProvider: productFileProvider,
            logger: services.logger
        )

        return try TrUAPIWorkerRuntime(
            productUrl: engine.productUrl,
            executionModel: services.makeExecution(
                productId: productId,
                routers: context.routers,
                purpose: .worker(chatMessaging: context.chat, attempt: attempt)
            ),
            engine: quickJs ? .quickJs { try await self.loadModule(source) } : .webView(engine.engineFactory),
            logger: services.logger
        )
    }

    private func loadModule(_ source: ProductWorkerSource) throws -> Data {
        let path = source.entryRelativePath
        guard !path.hasPrefix("/"), !path.split(separator: "/").contains(".."),
              let data = productFileProvider.load(for: source.contentId, relativePath: path) else {
            throw URLError(.fileDoesNotExist)
        }

        return data
    }

    /// The published worker or a script installed through debug settings.
    func workerSource(for productId: ProductId) async throws -> ProductWorkerSource {
        // Its 1 s and 2 s backoffs fit inside the core's startup deadline.
        let resolved = try await contentLoader.openWorker(productId, policy: .attempts(3))
        if let published = ProductWorkerSource.published(for: resolved) {
            // Fetched before the engine boots: the scheme handler reads the
            // archive off disk, and a page loaded before it is there fails as a
            // missing module rather than waiting.
            _ = try await dotNsResolver.resolveToLocalURL(dotNsName: published.contentId.rawValue)

            return published
        }

        guard let installed = ProductWorkerSource.installedByHand(for: resolved, entryPath: {
            productFileProvider.manualScriptEntryPath(productId: $0)
        }) else {
            throw TrUAPIWorkerError.noWorker(productId)
        }

        return installed
    }
}
