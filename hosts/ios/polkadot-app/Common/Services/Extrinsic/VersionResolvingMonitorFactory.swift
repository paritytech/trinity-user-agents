import Foundation
import ExtrinsicService
import Operation_iOS
import SubstrateSdk

/// Submits each transaction through the monitor factory for the version its runtime takes it in at
/// submission.
final class VersionResolvingMonitorFactory {
    private let factories: ExtrinsicToolsByVersion<ExtrinsicSubmitMonitorFactoryProtocol>
    private let operationQueue: OperationQueue

    init(factories: ExtrinsicToolsByVersion<ExtrinsicSubmitMonitorFactoryProtocol>, operationQueue: OperationQueue) {
        self.factories = factories
        self.operationQueue = operationQueue
    }
}

extension VersionResolvingMonitorFactory: ExtrinsicSubmitMonitorFactoryProtocol {
    func submitAndMonitorWrapper(
        extrinsicBuilderClosure: @escaping ExtrinsicBuilderClosure,
        origin: ExtrinsicOriginDefining,
        params: ExtrinsicSubmissionParams
    ) -> CompoundOperationWrapper<ExtrinsicMonitorSubmission> {
        factories.resolvingWrapper(operationQueue: operationQueue) { factory in
            factory.submitAndMonitorWrapper(
                extrinsicBuilderClosure: extrinsicBuilderClosure,
                origin: origin,
                params: params
            )
        }
    }

    func submitAndMonitorWrapper(
        extrinsicBuilderClosure: @escaping ExtrinsicBuilderIndexedClosure,
        origin: ExtrinsicOriginDefining,
        indexes: IndexSet,
        params: ExtrinsicIndexedSubmissionParams
    ) -> CompoundOperationWrapper<ExtrinsicRetriableResult<ExtrinsicMonitorSubmission>> {
        factories.resolvingWrapper(operationQueue: operationQueue) { factory in
            factory.submitAndMonitorWrapper(
                extrinsicBuilderClosure: extrinsicBuilderClosure,
                origin: origin,
                indexes: indexes,
                params: params
            )
        }
    }
}
