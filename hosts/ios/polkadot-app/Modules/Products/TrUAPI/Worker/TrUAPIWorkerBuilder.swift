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

/// Assembles one product's worker: its archive, its Worker execution, and what its
/// entry module runs in, a headless web view or the core's script engine.
actor TrUAPIWorkerBuilder: TrUAPIWorkerBuilding {
    private let contentLoader: any ProductContentLoading
    private let dotNsResolver: any DotNsResolverProtocol
    private let productFileProvider: any ChatProductFileProviding
    private let contexts: ProductWorkerContexts
    private let services: ProductExecutionServices
    private let coreRemoteConfig: any CoreRemoteConfigStoreProtocol

    init(
        contentLoader: any ProductContentLoading,
        dotNsResolver: any DotNsResolverProtocol,
        productFileProvider: any ChatProductFileProviding,
        contexts: ProductWorkerContexts,
        services: ProductExecutionServices,
        coreRemoteConfig: any CoreRemoteConfigStoreProtocol
    ) {
        self.contentLoader = contentLoader
        self.dotNsResolver = dotNsResolver
        self.productFileProvider = productFileProvider
        self.contexts = contexts
        self.services = services
        self.coreRemoteConfig = coreRemoteConfig
    }

    func makeRuntime(attempt: WorkerAttempt) async throws -> any TrUAPIWorkerRunning {
        if coreRemoteConfig.isOn(.scriptWorkersEnabled) {
            try await makeCoreRuntime(attempt: attempt)
        } else {
            try await makeWebViewRuntime(attempt: attempt)
        }
    }

    /// The published worker or a script installed through debug settings.
    func workerSource(for productId: ProductId) async throws -> ProductWorkerSource {
        try await openWorker(of: productId).source
    }

    /// The same worker as ``workerSource(for:)``, as the files the core reads it from.
    func workerScript(for productId: ProductId) async throws -> ProductWorkerScript {
        let worker = try await openWorker(of: productId)
        let installedFolder = productFileProvider.manualScriptFolder(productId: worker.source.contentId)
        guard let folder = worker.archive ?? installedFolder else {
            throw TrUAPIWorkerError.noWorker(productId)
        }

        return ProductWorkerScript(folder: folder, entry: worker.source.entryRelativePath)
    }
}

private extension TrUAPIWorkerBuilder {
    func makeWebViewRuntime(attempt: WorkerAttempt) async throws -> WebViewWorkerRuntime {
        let productId = attempt.productId()
        let source = try await workerSource(for: productId)
        let context = contexts.context(for: productId)

        let engine = try ChatProductEngineFactory.makeContext(
            source: source,
            productFileProvider: productFileProvider,
            logger: services.logger
        )

        return try WebViewWorkerRuntime(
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

    func makeCoreRuntime(attempt: WorkerAttempt) async throws -> CoreWorkerRuntime {
        let productId = attempt.productId()
        let script = try await workerScript(for: productId)
        let context = contexts.context(for: productId)

        return try CoreWorkerRuntime(
            script: script,
            executionModel: services.makeExecution(
                productId: productId,
                routers: context.routers,
                purpose: .worker(chatMessaging: context.chat, attempt: attempt)
            ),
            logger: services.logger
        )
    }

    struct OpenedWorker {
        let source: ProductWorkerSource
        /// Where a published worker's archive is on disk. A script installed by hand has none.
        let archive: URL?
    }

    func openWorker(of productId: ProductId) async throws -> OpenedWorker {
        // Its 1 s and 2 s backoffs fit inside the core's startup deadline.
        let resolved = try await contentLoader.openWorker(productId, policy: .attempts(3))
        if let published = ProductWorkerSource.published(for: resolved) {
            // Fetched before the engine boots: the scheme handler reads the
            // archive off disk, and a page loaded before it is there fails as a
            // missing module rather than waiting.
            let archive = try await dotNsResolver.resolveToLocalURL(dotNsName: published.contentId.rawValue)

            return OpenedWorker(source: published, archive: archive)
        }

        guard let installed = ProductWorkerSource.installedByHand(for: resolved, entryPath: {
            productFileProvider.manualScriptEntryPath(productId: $0)
        }) else {
            throw TrUAPIWorkerError.noWorker(productId)
        }

        return OpenedWorker(source: installed, archive: nil)
    }
}
