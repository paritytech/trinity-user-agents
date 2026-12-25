import Foundation
import EventCenter
import SubstrateSdkExt

public struct RuntimeMetadataSyncCompleted: EventProtocol {
    public let chainId: ChainModel.Id
    public let version: RuntimeVersion

    public init(chainId: ChainModel.Id, version: RuntimeVersion) {
        self.chainId = chainId
        self.version = version
    }

    public func accept(visitor: EventVisitorProtocol) {
        (visitor as? ChainRegistryEventVisiting)?.processRuntimeChainMetadataSyncCompleted(event: self)
    }
}
