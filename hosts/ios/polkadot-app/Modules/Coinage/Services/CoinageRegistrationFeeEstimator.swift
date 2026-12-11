import BigInt
import Coinage
import ExtrinsicService
import Foundation
import SubstrateSdk

/// Estimates the fee of the installation registration extrinsic on the contract's chain, at the version the
/// durable engine submits it in: both resolve the version for
/// ``RequiredTransactionExtensions/installationRegistration`` when they build.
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
            .createOperationFactory(chain: chain, requiring: RequiredTransactionExtensions.installationRegistration)
            .estimateFeeOperation(builder, origin: origin, payingIn: nil)
            .asyncExecute()
            .amount
    }
}
