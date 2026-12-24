import struct TrUAPIHost.ProductId
import Foundation

public enum ScriptExecutorError: Error, LocalizedError {
    case engineNotInitialized
    case engineInitFailed
    case scriptNotFound(productId: ProductId)
    case deallocated

    public var errorDescription: String? {
        switch self {
        case .engineNotInitialized:
            "Script engine not initialized"
        case .engineInitFailed:
            "Failed to initialize JS engine"
        case let .scriptNotFound(productId):
            "Script not found for product: \(productId)"
        case .deallocated:
            "Script executor was deallocated"
        }
    }
}
