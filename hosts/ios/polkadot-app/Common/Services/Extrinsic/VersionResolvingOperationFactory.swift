import Foundation
import ExtrinsicService
import Operation_iOS
import SubstrateSdk

/// Builds each transaction with the operation factory for the version its runtime takes it in when it
/// is built.
final class VersionResolvingOperationFactory {
    let connection: JSONRPCEngine

    private let factories: ExtrinsicToolsByVersion<ExtrinsicOperationFactoryProtocol>
    private let operationQueue: OperationQueue

    init(
        connection: JSONRPCEngine,
        factories: ExtrinsicToolsByVersion<ExtrinsicOperationFactoryProtocol>,
        operationQueue: OperationQueue
    ) {
        self.connection = connection
        self.factories = factories
        self.operationQueue = operationQueue
    }
}

extension VersionResolvingOperationFactory: ExtrinsicOperationFactoryProtocol {
    func estimateFeeOperation(
        _ closure: @escaping ExtrinsicBuilderIndexedClosure,
        origin: ExtrinsicOriginDefining,
        payingIn chainAssetId: ChainAssetId?,
        indexes: IndexSet
    ) -> CompoundOperationWrapper<FeeIndexedExtrinsicResult> {
        factories.resolvingWrapper(operationQueue: operationQueue) { factory in
            factory.estimateFeeOperation(closure, origin: origin, payingIn: chainAssetId, indexes: indexes)
        }
    }

    func submit(
        _ closure: @escaping ExtrinsicBuilderIndexedClosure,
        origin: ExtrinsicOriginDefining,
        payingIn chainAssetId: ChainAssetId?,
        indexes: IndexSet
    ) -> CompoundOperationWrapper<SubmitIndexedExtrinsicResult> {
        factories.resolvingWrapper(operationQueue: operationQueue) { factory in
            factory.submit(closure, origin: origin, payingIn: chainAssetId, indexes: indexes)
        }
    }

    func buildExtrinsic(
        _ closure: @escaping ExtrinsicBuilderClosure,
        origin: ExtrinsicOriginDefining,
        payingIn chainAssetId: ChainAssetId?
    ) -> CompoundOperationWrapper<ExtrinsicBuiltModel> {
        factories.resolvingWrapper(operationQueue: operationQueue) { factory in
            factory.buildExtrinsic(closure, origin: origin, payingIn: chainAssetId)
        }
    }

    func buildExtrinsics(
        _ closure: @escaping ExtrinsicBuilderIndexedClosure,
        origin: ExtrinsicOriginDefining,
        payingIn chainAssetId: ChainAssetId?,
        indexes: IndexSet
    ) -> CompoundOperationWrapper<[ExtrinsicBuiltModel]> {
        factories.resolvingWrapper(operationQueue: operationQueue) { factory in
            factory.buildExtrinsics(closure, origin: origin, payingIn: chainAssetId, indexes: indexes)
        }
    }
}
