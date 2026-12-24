import Foundation
import BulletinChain
@preconcurrency import Products
import TrUAPIHost

enum TrUAPIWorkerError: Error, CustomStringConvertible {
    case noWorker(ProductId)

    var description: String {
        switch self {
        case let .noWorker(productId): "\(productId) publishes no worker"
        }
    }
}

/// Provides a worker's source and product-scoped services for one attempt.
actor TrUAPIWorkerBuilder: WorkerHost, TrUAPIWorkerBuilding {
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

    func prepare(attempt: WorkerAttempt) async throws -> WorkerEnvironment {
        do {
            let productId = attempt.productId()
            let source = try await workerSource(for: productId)
            try Task.checkCancellation()
            let context = contexts.context(for: productId)
            return try services.makeExecution(
                productId: productId,
                routers: context.routers,
                purpose: .worker(chatMessaging: context.chat, attempt: attempt)
            ) { execution, chains, _ in
                try execution.workerEnvironment(source: source) { chains.closeAll() }
            }
        } catch let error as HostRejection {
            throw error
        } catch {
            throw HostRejection.Rejected(reason: String(describing: error))
        }
    }

    func makeRuntime(attempt: WorkerAttempt) async throws -> TrUAPIWorkerRuntime {
        let productId = attempt.productId()
        let (source, _) = try await resolveWorker(for: productId)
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
            engineFactory: engine.engineFactory,
            logger: services.logger
        )
    }

    /// The published worker or a script installed through debug settings.
    func workerSource(for productId: ProductId) async throws -> WorkerSource {
        let (source, archive) = try await resolveWorker(for: productId)
        if let archive {
            return .archive(root: archive.path, entrypoint: source.entryRelativePath)
        }
        guard let data = productFileProvider.load(for: source.contentId, relativePath: source.entryRelativePath) else {
            throw TrUAPIWorkerError.noWorker(productId)
        }

        return .installed(source: data)
    }

    private func resolveWorker(for productId: ProductId) async throws -> (ProductWorkerSource, URL?) {
        // Its 1 s and 2 s backoffs fit inside the core's startup deadline.
        let resolved = try await contentLoader.openWorker(productId, policy: .attempts(3))
        if let published = ProductWorkerSource.published(for: resolved) {
            // Fetched before the engine boots: the scheme handler reads the
            // archive off disk, and a page loaded before it is there fails as a
            // missing module rather than waiting.
            let archive = try await dotNsResolver.resolveToLocalURL(dotNsName: published.contentId.rawValue)

            return (published, archive)
        }

        guard let installed = ProductWorkerSource.installedByHand(for: resolved, entryPath: {
            productFileProvider.manualScriptEntryPath(productId: $0)
        }) else {
            throw TrUAPIWorkerError.noWorker(productId)
        }

        return (installed, nil)
    }
}
