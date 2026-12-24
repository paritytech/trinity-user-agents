import enum TrUAPIHost.ExecutableKind
import struct TrUAPIHost.ProductId
import AsyncExtensions
import BackgroundExecution
import Foundation
import FoundationExt
import SDKLogger
import StructuredConcurrency

public actor ProductContentLoader {
    public struct Environment: Sendable {
        let pathProvider: NetworkPathProviding
        let backgroundExecutor: BackgroundExecuting
        let diagnostics: ProductLoadDiagnostics
        let dateProvider: DateProviding

        public init(
            pathProvider: NetworkPathProviding,
            backgroundExecutor: BackgroundExecuting,
            diagnostics: ProductLoadDiagnostics = ProductLoadDiagnostics(),
            dateProvider: DateProviding = NowDateProvider()
        ) {
            self.pathProvider = pathProvider
            self.backgroundExecutor = backgroundExecutor
            self.diagnostics = diagnostics
            self.dateProvider = dateProvider
        }
    }

    private enum Constants {
        static let minimumAgeBeforeRemoval: TimeInterval = 10 * 60
    }

    public struct Timing: Sendable {
        public var initialBackoff: Duration
        public var maxBackoff: Duration
        public var refreshPolicy: ProductLoadPolicy
        public var clock: any Clock<Duration>

        public init(
            initialBackoff: Duration = .seconds(1),
            maxBackoff: Duration = .seconds(30),
            refreshPolicy: ProductLoadPolicy = .attempts(3),
            clock: any Clock<Duration> = ContinuousClock()
        ) {
            self.initialBackoff = initialBackoff
            self.maxBackoff = maxBackoff
            self.refreshPolicy = refreshPolicy
            self.clock = clock
        }
    }

    private let fetcher: ProductUpdateFetching
    private let cache: ProductContentCaching
    private let environment: Environment
    private let timing: Timing
    private let logger: SDKLoggerProtocol
    private let updatesSubject = AsyncPassthroughSubject<ExecutableRelease>()

    fileprivate struct RunningRefresh {
        let id: UUID
        let kinds: Set<ExecutableKind>
        let task: Task<[ExecutableRelease], Never>
    }

    private var runningRefreshes: [ProductId: RunningRefresh] = [:]

    public init(
        fetcher: ProductUpdateFetching,
        cache: ProductContentCaching,
        environment: Environment,
        timing: Timing = Timing(),
        logger: SDKLoggerProtocol
    ) {
        self.fetcher = fetcher
        self.cache = cache
        self.environment = environment
        self.timing = timing
        self.logger = logger
    }
}

extension ProductContentLoader: ProductContentLoading {
    public func open(
        _ productId: ProductId,
        strategy: ExecutableKindStrategy,
        policy: ProductLoadPolicy,
        onPhase: @escaping ProductLoadPhaseHandler
    ) async throws -> ProductContent {
        if let cached = await cachedContent(productId, strategy: strategy) {
            scheduleRefresh(productId)
            return cached
        }

        try Task.checkCancellation()

        let (manifest, content) = try await retrying(
            productId,
            policy: policy,
            trigger: .open,
            onPhase: onPhase
        ) { [fetcher] in
            onPhase(.resolving)

            let manifest = try await fetcher.fetchManifest(productId)
            let kind = try manifest.product.servedKind(for: strategy)

            let archive = try await fetcher.stage(manifest.product.contentId(for: kind), onPhase: onPhase)

            return (manifest, ProductContent(resolved: manifest.product, kind: kind, archive: archive))
        }

        await cache.adopt(manifest)
        try await cache.apply(manifest.release(of: content.contentId, archive: content.archive))

        return content
    }

    public func openWorker(_ productId: ProductId, policy: ProductLoadPolicy) async throws -> ResolvedProduct {
        if let cached = try? await cache.manifest(productId) {
            await stageWorkerIfMissing(of: cached, policy: policy)
            scheduleRefresh(productId)
            return cached.product
        }

        let manifest = try await retrying(productId, policy: policy, trigger: .open) { [fetcher] in
            try await fetcher.fetchManifest(productId)
        }
        await cache.adopt(manifest)
        await stageWorkerIfMissing(of: manifest, policy: policy)

        return manifest.product
    }

    @discardableResult
    public func refresh(_ productId: ProductId, including kinds: Set<ExecutableKind>) async -> [ExecutableRelease] {
        // A refresh that needs more kinds runs after the one in flight, so two never commit at once.
        while let running = runningRefreshes[productId] {
            let updates = await finish(running, of: productId)

            if kinds.isSubset(of: running.kinds) {
                return updates
            }
        }

        let refresh = RunningRefresh(
            id: UUID(),
            kinds: kinds,
            task: Task { await performRefresh(productId, including: kinds) }
        )
        runningRefreshes[productId] = refresh

        return await finish(refresh, of: productId)
    }

    public func apply(_ release: ExecutableRelease) async {
        await cache.apply(release)
    }

    public func removeSupersededContent(keeping pinnedHashes: Set<String>) async {
        let cutoff = await environment.dateProvider.read().addingTimeInterval(-Constants.minimumAgeBeforeRemoval)
        await cache.removeSupersededContent(keeping: pinnedHashes, modifiedBefore: cutoff)
    }

    public nonisolated func updates() -> AnyAsyncSequence<ExecutableRelease> {
        updatesSubject.eraseToAnyAsyncSequence()
    }
}

private struct FetchedContent: Sendable {
    let manifest: ProductManifest
    let archives: [ProductId: DotNsResolvedContent]
}

private extension ProductManifest {
    func release(of contentId: ProductId, archive: DotNsResolvedContent?) -> ExecutableRelease {
        ExecutableRelease(
            contentId: contentId,
            archive: archive,
            record: records[RecordKey(name: contentId, key: ProductManifestRecords.executableKey)]
        )
    }
}

private extension ProductContentLoader {
    func cachedContent(_ productId: ProductId, strategy: ExecutableKindStrategy) async -> ProductContent? {
        guard
            let manifest = try? await cache.manifest(productId),
            let kind = try? manifest.product.servedKind(for: strategy),
            let contentId = try? manifest.product.contentId(for: kind),
            let archive = await cache.appliedArchive(of: contentId)
        else {
            return nil
        }

        return ProductContent(resolved: manifest.product, kind: kind, archive: archive)
    }

    func finish(_ refresh: RunningRefresh, of productId: ProductId) async -> [ExecutableRelease] {
        let updates = await refresh.task.value

        if runningRefreshes[productId]?.id == refresh.id {
            runningRefreshes[productId] = nil
        }

        return updates
    }

    func scheduleRefresh(_ productId: ProductId) {
        Task { await self.refresh(productId) }
    }

    func stageWorkerIfMissing(of manifest: ProductManifest, policy: ProductLoadPolicy) async {
        guard
            let worker = ProductWorkerSource.published(for: manifest.product),
            await cache.appliedArchive(of: worker.contentId) == nil
        else {
            return
        }

        do {
            let productId = manifest.product.id
            let archive = try await retrying(productId, policy: policy, trigger: .open) { [fetcher] in
                try await fetcher.stage(worker.contentId)
            }
            await cache.apply(manifest.release(of: worker.contentId, archive: archive))
        } catch {
            logger.error("Failed to stage the worker archive \(worker.contentId): \(error)")
        }
    }

    func performRefresh(_ productId: ProductId, including kinds: Set<ExecutableKind>) async -> [ExecutableRelease] {
        let applied = try? await cache.manifest(productId)

        guard applied != nil || !kinds.isEmpty else { return [] }

        var served: [ExecutableKind: ProductId] = [:]

        if let applied {
            served = await servedContentIds(of: applied.product)
        }

        let fetchedKinds = Array(kinds.union(served.keys))

        do {
            let latest = try await retrying(productId, policy: timing.refreshPolicy, trigger: .refresh) { [fetcher] in
                try await Self.fetchLatest(productId, kinds: fetchedKinds, using: fetcher)
            }

            return await commit(latest, served: Set(served.values))
        } catch {
            logger.error("Product refresh failed for \(productId): \(error)")
            return []
        }
    }

    func servedContentIds(of resolved: ResolvedProduct) async -> [ExecutableKind: ProductId] {
        var served: [ExecutableKind: ProductId] = [:]

        for kind in [ExecutableKind.app, .widget, .worker] {
            guard let contentId = try? resolved.contentId(for: kind) else { continue }

            if await cache.appliedArchive(of: contentId) != nil {
                served[kind] = contentId
            }
        }

        return served
    }

    static func fetchLatest(
        _ productId: ProductId,
        kinds: [ExecutableKind],
        using fetcher: ProductUpdateFetching
    ) async throws -> FetchedContent {
        let manifest = try await fetcher.fetchManifest(productId)
        let contentIds = Set(kinds.compactMap { try? manifest.product.contentId(for: $0) })

        var archives: [ProductId: DotNsResolvedContent] = [:]

        for contentId in contentIds {
            do {
                archives[contentId] = try await fetcher.stage(contentId)
            } catch DotNsContractError.contentHashNotFound {
                continue
            }
        }

        return FetchedContent(manifest: manifest, archives: archives)
    }

    func commit(_ latest: FetchedContent, served: Set<ProductId>) async -> [ExecutableRelease] {
        await cache.adopt(latest.manifest)

        var updates: [ExecutableRelease] = []

        for contentId in served {
            let release = latest.manifest.release(of: contentId, archive: latest.archives[contentId])

            guard
                let archive = release.archive,
                await cache.appliedArchive(of: contentId)?.contentHash == archive.contentHash
            else {
                updates.append(release)
                continue
            }

            await cache.apply(release)
        }

        for (contentId, archive) in latest.archives where !served.contains(contentId) {
            await cache.apply(latest.manifest.release(of: contentId, archive: archive))
        }

        updates.forEach(updatesSubject.send)

        return updates
    }

    func retrying<T: Sendable>(
        _ productId: ProductId,
        policy: ProductLoadPolicy,
        trigger: ProductLoadTrigger,
        onPhase: @escaping ProductLoadPhaseHandler = { _ in },
        _ operation: @escaping @Sendable () async throws -> T
    ) async throws -> T {
        let diagnosis = await environment.diagnostics.diagnosis(of: productId, trigger: trigger)

        let strategy = NetworkFetchRetryStrategy(
            classifier: ProductLoadErrorClassifier(),
            maxAttempts: policy.maxAttempts,
            backoff: NetworkFetchRetryStrategy.Backoff(initial: timing.initialBackoff, max: timing.maxBackoff),
            clock: timing.clock,
            pathProvider: environment.pathProvider,
            onEvent: { [logger] event in
                switch event {
                case .waitingForNetwork:
                    onPhase(.waitingForNetwork)
                case .networkRestored:
                    await diagnosis?.restart()
                case let .attemptFailed(attempt, error):
                    logger.warning("Product load attempt \(attempt) failed for \(productId): \(error)")
                    await diagnosis?.recordFailure(error)
                case let .willRetry(attempt):
                    onPhase(.retrying(attempt: attempt))
                case let .notRetryable(error):
                    diagnosis?.reportUnavailable(error)
                }
            }
        )

        return try await withRetry(strategy: strategy) { [backgroundExecutor = environment.backgroundExecutor] in
            try await backgroundExecutor.execute(operation)
        }
    }
}

private extension ProductLoadPolicy {
    var maxAttempts: Int? {
        switch self {
        case .untilCancelled:
            nil
        case let .attempts(limit):
            limit
        }
    }
}
