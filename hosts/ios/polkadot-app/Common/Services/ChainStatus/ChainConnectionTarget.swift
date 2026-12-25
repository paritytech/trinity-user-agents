import Foundation
import ChainRegistry
import PolkadotUI

/// The chains the app's own features read. The launch waits for them, and the app keeps their runtime metadata. To any
/// other chain of the stack it keeps only a connection.
enum ChainConnectionTarget: CaseIterable {
    case chat
    case assethub
    case bulletin

    init?(chainId: ChainModel.Id) {
        guard let target = Self.allCases.first(where: { $0.chainId == chainId }) else { return nil }
        self = target
    }

    var chainId: ChainModel.Id {
        switch self {
        case .chat:
            AppConfig.Chains.chatChain
        case .bulletin:
            AppConfig.Chains.bulletInChain
        case .assethub:
            AppConfig.Chains.assethubChain
        }
    }

    /// A name for people to read, since the registry names a chain by its role in the stack, such as `AssetHub`. Not
    /// localized, as chain names never were.
    var title: String {
        switch self {
        case .chat:
            "People Chain"
        case .bulletin:
            "Bulletin Chain"
        case .assethub:
            "Hub Chain"
        }
    }

    /// How long the chain takes to make a block. `StackChainsSource` gives the registry the same value.
    var blockTime: Duration {
        switch self {
        case .chat,
             .assethub:
            .seconds(2)
        case .bulletin:
            .seconds(6)
        }
    }

    var statusIcon: ChainStatusIcon {
        switch self {
        case .chat:
            .people
        case .bulletin:
            .bulletin
        case .assethub:
            .assetHub
        }
    }
}

extension NetworkStatus {
    var connectionState: ChainConnectionState {
        switch self {
        case .connected:
            .connected
        case .connecting:
            .connecting
        case .waitingForNetwork:
            .offline
        }
    }
}

extension ChainConnectionState {
    var localizedTitle: String {
        switch self {
        case .connected:
            String(localized: .Common.chainConnectionStatusConnected)
        case .connecting:
            String(localized: .Common.chainConnectionStatusConnecting)
        case .offline:
            String(localized: .Common.chainConnectionStatusOffline)
        }
    }
}
