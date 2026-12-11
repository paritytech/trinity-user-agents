import Products
import TrUAPIHost

protocol TrUAPIWorkerClaiming: Sendable {
    func release()
}

extension NativeWorkerClaim: TrUAPIWorkerClaiming {}

protocol TrUAPIWorkerReferencing: Sendable {
    func claim(_ productId: ProductId) throws -> any TrUAPIWorkerClaiming
    func workerExited(productId: ProductId)
}

extension TrUAPIHostRuntime: TrUAPIWorkerReferencing {
    func claim(_ productId: ProductId) throws -> any TrUAPIWorkerClaiming {
        guard let claim = claimWorker(productId: productId) else {
            throw TrUAPIWorkerError.noWorker(productId)
        }
        return claim
    }
}
