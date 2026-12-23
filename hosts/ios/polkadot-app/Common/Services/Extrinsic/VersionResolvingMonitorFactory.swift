import Foundation
import ExtrinsicService
import Operation_iOS
import SubstrateSdk

final class VersionResolvingMonitorFactory {
    private let factories: ExtrinsicToolsByVersion<ExtrinsicSubmitMonitorFactoryProtocol>

    init(factories: ExtrinsicToolsByVersion<ExtrinsicSubmitMonitorFactoryProtocol>) {
        self.factories = factories
    }
}

extension VersionResolvingMonitorFactory: ExtrinsicSubmitMonitorFactoryProtocol {
    func submitAndMonitorWrapper(
        extrinsicBuilderClosure: @escaping ExtrinsicBuilderClosure,
        origin: ExtrinsicOriginDefining,
        params: ExtrinsicSubmissionParams
    ) -> CompoundOperationWrapper<ExtrinsicMonitorSubmission> {
        factories.resolvingWrapper { factory in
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
        factories.resolvingWrapper { factory in
            factory.submitAndMonitorWrapper(
                extrinsicBuilderClosure: extrinsicBuilderClosure,
                origin: origin,
                indexes: indexes,
                params: params
            )
        }
    }
}
