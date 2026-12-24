import Foundation
import SubstrateSdk
import ExtrinsicService

/// Every asset pays fees through the default estimator.
struct NoCustomFeeEstimatorFactory: ExtrinsicCustomFeeEstimatingFactoryProtocol {
    func createCustomFeeEstimator(for _: ChainAssetProtocol) -> ExtrinsicFeeEstimating? {
        nil
    }
}
