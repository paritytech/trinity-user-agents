import Foundation
import Products
import TrUAPIHost

extension AppConfig {
    enum KnownIPFS {
        static var main: URL {
            StackServicesStore.shared.urls()!.ipfsGateway
        }
    }

    enum DotNs {
        static let dotNsBrowse = "browse"

        static func config() throws -> DotNsConfig {
            guard
                let services = StackServicesStore.shared.services(),
                let urls = StackServicesStore.shared.urls()
            else {
                throw StackServicesUnavailable()
            }

            return DotNsConfig(
                contractsChainId: AppConfig.Chains.assethubChain,
                resolverContractAddress: services.dotnsContentResolver,
                nameRegistryContractAddress: services.dotnsRegistry,
                ipfsGatewayBaseUrl: urls.ipfsGateway
            )
        }
    }
}
