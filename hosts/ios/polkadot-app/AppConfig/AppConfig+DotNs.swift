import Foundation
import Products
import TrUAPIHost

extension AppConfig {
    enum KnownIPFS {
        static var main: URL {
            StackServicesStore.shared.services()!.ipfsGatewayUrl
        }
    }

    enum DotNs {
        static let dotNsBrowse = "browse"

        static let dotNsGameWebview = "game-webview"
        static let dotNsCollectibles = privilegedProductLabel(product: .collectibles)

        static func config() throws -> DotNsConfig {
            guard let services = StackServicesStore.shared.services() else {
                throw StackServicesUnavailable()
            }

            return DotNsConfig(
                contractsChainId: AppConfig.Chains.assethubChain,
                resolverContractAddress: services.dotnsContentResolver,
                nameRegistryContractAddress: services.dotnsRegistry,
                ipfsGatewayBaseUrl: services.ipfsGatewayUrl
            )
        }
    }
}
