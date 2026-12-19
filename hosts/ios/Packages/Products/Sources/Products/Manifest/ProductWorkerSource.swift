import struct TrUAPIHost.ProductId
import enum TrUAPIHost.WorkerSource
import func TrUAPIHost.resolveWorkerSource

/// Which surface a worker is being started for. A worker declares the surfaces
/// it serves, and a host must not run it for one it did not declare.
public enum ProductWorkerModality: Hashable, Sendable {
    case chat
    case pocket
}

public extension ResolvedProduct {
    func workerSource(installedEntrypoint: String? = nil) -> WorkerSource? {
        resolveWorkerSource(
            productId: id,
            publishedEntrypoint: executables.worker?.entrypoint,
            fallback: installedEntrypoint.map { .installed(entrypoint: $0) }
        )
    }

    func chatWorkerContentId(installedEntrypoint: String?) -> ProductId? {
        guard executables.worker?.serves(.chat) != false else { return nil }

        switch workerSource(installedEntrypoint: installedEntrypoint) {
        case let .archive(contentId, _),
             let .installed(contentId, _): return contentId
        case .development,
             nil: return nil
        }
    }
}

public extension ProductExecutable.Worker {
    /// Whether this worker declares `modality`.
    func serves(_ modality: ProductWorkerModality) -> Bool {
        modalities.contains { $0.kind == modality }
    }
}
