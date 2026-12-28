import ExtrinsicService
import Individuality
import SubstrateSdk

struct StatementStoreDryRunFactoryProvider: DryRunOperationFactoryProviding {
    let chain: ChainProtocol
    let extrinsicFacade: ExtrinsicSubmissionMonitorFacade

    func operationFactory() async throws -> ExtrinsicOperationFactoryProtocol {
        try await extrinsicFacade.createOperationFactory(chain: chain, building: .statementStore)
    }
}
