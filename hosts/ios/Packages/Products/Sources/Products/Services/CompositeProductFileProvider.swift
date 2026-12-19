import struct TrUAPIHost.ProductId
import enum TrUAPIHost.WorkerSource
import Foundation

public protocol ChatProductFileProviding {
    func scriptHandler(for source: WorkerSource) -> ProductScriptSchemeHandler?

    /// Entry module of a script installed by hand through debug settings, or nil when there is
    /// none. Published workers declare their entrypoint in the manifest instead.
    func manualScriptEntryPath(productId: ProductId) -> String?
}

public final class CompositeProductFileProvider: ChatProductFileProviding, ProductFileProviding {
    private let dotNsContentStorage: DotNsContentStorageProtocol
    private let chatScriptStorage: ChatScriptStorageProtocol
    private let contentHashCache: ContentHashCacheProtocol

    public init(
        dotNsContentStorage: DotNsContentStorageProtocol,
        chatScriptStorage: ChatScriptStorageProtocol,
        contentHashCache: ContentHashCacheProtocol
    ) {
        self.dotNsContentStorage = dotNsContentStorage
        self.chatScriptStorage = chatScriptStorage
        self.contentHashCache = contentHashCache
    }

    public func scriptHandler(for source: WorkerSource) -> ProductScriptSchemeHandler? {
        switch source {
        case let .archive(contentId, entrypoint):
            ProductScriptSchemeHandler(productId: contentId, entryRelativePath: entrypoint, productFileProvider: self)
        case let .installed(contentId, entrypoint):
            ProductScriptSchemeHandler(
                productId: contentId,
                entryRelativePath: entrypoint,
                productFileProvider: chatScriptStorage
            )
        case .development: nil
        }
    }

    public func load(for productId: ProductId, relativePath: String) -> Data? {
        guard let contentHash = resolveContentHash(productId: productId) else { return nil }

        return dotNsContentStorage.loadContent(contentHash: contentHash, relativePath: relativePath)
    }

    public func manualScriptEntryPath(productId: ProductId) -> String? {
        guard chatScriptStorage.scriptExists(productId: productId) else { return nil }

        return chatScriptStorage.chatEntrypointRelativePath()
    }

    // MARK: - Private

    private func resolveContentHash(productId: ProductId) -> String? {
        contentHashCache.getContentHash(name: productId.rawValue)
    }
}
