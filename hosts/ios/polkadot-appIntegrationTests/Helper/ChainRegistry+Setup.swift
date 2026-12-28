import Foundation
import Keystore_iOS
import SDKLogger
import ChainRegistry
@testable import polkadot_app

extension ChainRegistryFacade {
    static func setupForIntegrationTest(
        with storageFacade: StorageFacadeProtocol,
        logger: LoggerProtocol = Logger.shared
    ) -> ChainRegistryProtocol {
        let chainRegistry = ChainRegistryFactory.createDefaultRegistry(
            from: storageFacade,
            settings: InMemorySettingsManager()
        ).registry
        chainRegistry.syncUp()

        let target = NSObject()

        let semaphore = DispatchSemaphore(value: 0)
        chainRegistry.chainsSubscribe(
            target, runningInQueue: .global()
        ) { changes in
            if !changes.isEmpty {
                logger.debug("Integration Test setup: \(changes)")
                semaphore.signal()
            }
        }

        semaphore.wait()

        chainRegistry.chainsUnsubscribe(target)

        return chainRegistry
    }
}
