import ExtrinsicService
import Foundation
import SubstrateSdk

struct ExtrinsicMonitorFactoryMaker: ExtrinsicToolsMaking {
    let chain: ChainProtocol
    let extrinsicServiceFactory: ExtrinsicServiceCreating
    let statusService: ExtrinsicStatusServiceProtocol
    let operationQueue: OperationQueue
    let logger: LoggerProtocol

    func makeTools(for version: Extrinsic.Version) throws -> ExtrinsicSubmitMonitorFactoryProtocol {
        try ExtrinsicSubmissionMonitorFactory(
            submissionService: extrinsicServiceFactory.createExtrinsicService(chain: chain, extrinsicVersion: version),
            statusService: statusService,
            operationQueue: operationQueue,
            logger: logger
        )
    }
}
