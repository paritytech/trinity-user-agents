import Foundation

public struct RuntimeProviderChain: Equatable {
    public let chainId: ChainModel.Id
    public let name: String
    public let isEthereumBased: Bool

    public init(
        chainId: ChainModel.Id,
        name: String,
        isEthereumBased: Bool
    ) {
        self.chainId = chainId
        self.name = name
        self.isEthereumBased = isEthereumBased
    }
}
