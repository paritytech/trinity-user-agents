import BigInt
import Coinage
import ExtrinsicService
import Foundation
import SubstrateSdk

/// Estimates at the version the durable engine submits in, because both resolve it for
/// `HostTransaction.installationRegistration` when they build.
final class CoinageRegistrationFeeEstimator: RegistrationFeeEstimating, @unchecked Sendable {
    private let chain: ChainProtocol
    private let extrinsicFacade: ExtrinsicSubmissionMonitorFacade

    init(chain: ChainProtocol, extrinsicFacade: ExtrinsicSubmissionMonitorFacade) {
        self.chain = chain
        self.extrinsicFacade = extrinsicFacade
    }

    func estimateFee(
        _ builder: @escaping ExtrinsicBuilderClosure,
        origin: any ExtrinsicOriginDefining
    ) async throws -> BigUInt {
        try await extrinsicFacade
            .createOperationFactory(chain: chain, building: .installationRegistration)
            .estimateFeeOperation(builder, origin: origin, payingIn: nil)
            .asyncExecute()
            .amount
    }
}
