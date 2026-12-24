import enum TrUAPIHost.ExecutableKind
import struct TrUAPIHost.ProductId
import AsyncExtensions
import Foundation

public enum ProductLoadPolicy: Equatable, Sendable {
    case untilCancelled
    case attempts(Int)
}

public enum ExecutableKindStrategy: Equatable, Sendable {
    case fixed(ExecutableKind)
    case withAppFallback(ExecutableKind)
}

public enum ProductLoadPhase: Equatable, Sendable {
    case resolving
    case downloading(downloadedBytes: Int64, totalBytes: Int64?)
    case unpacking
    case waitingForNetwork
    case retrying(attempt: Int)
}

public typealias ProductLoadPhaseHandler = @Sendable (ProductLoadPhase) -> Void

public struct ProductContent: Equatable, Sendable {
    public let resolved: ResolvedProduct
    public let kind: ExecutableKind
    public let archive: DotNsResolvedContent

    public init(resolved: ResolvedProduct, kind: ExecutableKind, archive: DotNsResolvedContent) {
        self.resolved = resolved
        self.kind = kind
        self.archive = archive
    }

    public var contentId: ProductId {
        get throws { try resolved.contentId(for: kind) }
    }
}

/// A nil `archive` removes the applied one; `record` is nil for a legacy product.
public struct ExecutableRelease: Equatable, Sendable {
    public let contentId: ProductId
    public let archive: DotNsResolvedContent?
    public let record: ProductManifest.Record?

    public init(
        contentId: ProductId,
        archive: DotNsResolvedContent?,
        record: ProductManifest.Record? = nil
    ) {
        self.contentId = contentId
        self.archive = archive
        self.record = record
    }
}

public protocol ProductContentLoading: Sendable {
    /// `content.kind` is the kind actually served.
    func open(
        _ productId: ProductId,
        strategy: ExecutableKindStrategy,
        policy: ProductLoadPolicy,
        onPhase: @escaping ProductLoadPhaseHandler
    ) async throws -> ProductContent
    /// A failed worker download keeps the declared worker instead of falling back to legacy.
    func openWorker(_ productId: ProductId, policy: ProductLoadPolicy) async throws -> ResolvedProduct
    /// Covers applied executables, plus `kinds` the product publishes: one of those with no applied
    /// archive is downloaded and applied without a release.
    @discardableResult
    func refresh(_ productId: ProductId, including kinds: Set<ExecutableKind>) async -> [ExecutableRelease]
    func apply(_ release: ExecutableRelease) async
    /// Applied archives are always kept; `pinnedHashes` adds pending and served ones.
    func removeSupersededContent(keeping pinnedHashes: Set<String>) async
    func updates() -> AnyAsyncSequence<ExecutableRelease>
}

public extension ProductContentLoading {
    @discardableResult
    func refresh(_ productId: ProductId) async -> [ExecutableRelease] {
        await refresh(productId, including: [])
    }

    func open(
        _ productId: ProductId,
        strategy: ExecutableKindStrategy,
        policy: ProductLoadPolicy
    ) async throws -> ProductContent {
        try await open(productId, strategy: strategy, policy: policy, onPhase: { _ in })
    }
}
