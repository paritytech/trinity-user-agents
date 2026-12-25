import Foundation
import Operation_iOS
import SDKLogger
import EventCenter

public protocol RuntimeProviderFactoryProtocol {
    func createRuntimeProvider(for chain: ChainModel) -> RuntimeProviderProtocol
}

public final class RuntimeProviderFactory {
    public let repository: AnyDataProviderRepository<RuntimeMetadataItem>
    public let signedExtensionCodersFactory: SignedExtensionCodersFactoryProtocol
    public let eventCenter: EventCenterProtocol
    public let operationQueue: OperationQueue
    public let logger: SDKLoggerProtocol

    public init(
        repository: AnyDataProviderRepository<RuntimeMetadataItem>,
        signedExtensionCodersFactory: SignedExtensionCodersFactoryProtocol,
        eventCenter: EventCenterProtocol,
        operationQueue: OperationQueue,
        logger: SDKLoggerProtocol
    ) {
        self.repository = repository
        self.signedExtensionCodersFactory = signedExtensionCodersFactory
        self.eventCenter = eventCenter
        self.operationQueue = operationQueue
        self.logger = logger
    }
}

extension RuntimeProviderFactory: RuntimeProviderFactoryProtocol {
    public func createRuntimeProvider(for chain: ChainModel) -> RuntimeProviderProtocol {
        let snapshotOperationFactory = RuntimeSnapshotFactory(
            chainId: chain.chainId,
            repository: repository,
            runtimeTypeRegistryFactory: RuntimeTypeRegistryFactory(
                signedExtensionCodersFactory: signedExtensionCodersFactory,
                logger: logger
            )
        )

        return RuntimeProvider(
            chainModel: chain,
            snapshotOperationFactory: snapshotOperationFactory,
            eventCenter: eventCenter,
            operationQueue: operationQueue,
            logger: logger
        )
    }
}
