import Foundation
import Operation_iOS
import ExtrinsicService
import SubstrateSdk

/// Every extrinsic pays its fee in the chain's native asset.
struct ExtrinsicFeeInstallingFactory: ExtrinsicFeeInstallingFactoryProtocol {
    func createFeeInstallerWrapper(
        chainAsset _: ChainAssetProtocol,
        accountClosure _: @escaping () throws -> AccountProtocol
    ) -> CompoundOperationWrapper<ExtrinsicFeeInstalling> {
        CompoundOperationWrapper.createWithResult(ExtrinsicNativeFeeInstaller())
    }
}
