import Foundation
import ChainRegistry

typealias ChainRegistryLazyClosure = () -> ChainRegistryProtocol

enum ChainRegistryFacade {
    private static let services = ChainRegistryFactory.createDefaultRegistry()
    static let sharedRegistry = services.registry
    static let chainSync = services.chainSync
}
