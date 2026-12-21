import Foundation
import Products
import TrUAPIHost

extension AppConfig {
    enum KnownIPFS {
        static var main: URL {
            StackServicesStore.shared.launchedServices().urls.ipfsGateway
        }
    }

    enum DotNs {
        static let dotNsBrowse = "browse"

        static func config() -> DotNsConfig {
            let launched = StackServicesStore.shared.launchedServices()
            return DotNsConfig(
                contractsChainId: AppConfig.Chains.assethubChain,
                resolverContractAddress: launched.services.dotnsContentResolver,
                nameRegistryContractAddress: launched.services.dotnsRegistry,
                ipfsGatewayBaseUrl: launched.urls.ipfsGateway
            )
        }
    }
}
