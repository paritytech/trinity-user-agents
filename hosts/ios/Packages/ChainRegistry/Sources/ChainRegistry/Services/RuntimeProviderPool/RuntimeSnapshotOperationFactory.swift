import Foundation
import SubstrateSdk
import Operation_iOS

public protocol RuntimeSnapshotFactoryProtocol {
    func createRuntimeSnapshotWrapper(
        for chain: RuntimeProviderChain
    ) -> CompoundOperationWrapper<RuntimeSnapshot?>
}

public final class RuntimeSnapshotFactory {
    public let chainId: ChainModel.Id
    public let repository: AnyDataProviderRepository<RuntimeMetadataItem>
    public let runtimeTypeRegistryFactory: RuntimeTypeRegistryFactoryProtocol

    public init(
        chainId: ChainModel.Id,
        repository: AnyDataProviderRepository<RuntimeMetadataItem>,
        runtimeTypeRegistryFactory: RuntimeTypeRegistryFactoryProtocol
    ) {
        self.chainId = chainId
        self.repository = repository
        self.runtimeTypeRegistryFactory = runtimeTypeRegistryFactory
    }
}

extension RuntimeSnapshotFactory: RuntimeSnapshotFactoryProtocol {
    public func createRuntimeSnapshotWrapper(
        for chain: RuntimeProviderChain
    ) -> CompoundOperationWrapper<RuntimeSnapshot?> {
        let runtimeMetadataOperation = repository.fetchOperation(
            by: chainId,
            options: RepositoryFetchOptions()
        )

        let snapshotOperation = ClosureOperation<RuntimeSnapshot?> { [runtimeTypeRegistryFactory] in
            guard let runtimeMetadataItem = try runtimeMetadataOperation
                .extractNoCancellableResultData() else {
                return nil
            }

            let info = try runtimeTypeRegistryFactory.createForMetadataAndDefaultTyping(
                chain: chain,
                runtimeMetadataItem: runtimeMetadataItem
            )

            return RuntimeSnapshot(
                typeRegistryCatalog: info.typeRegistryCatalog,
                specVersion: runtimeMetadataItem.version,
                txVersion: runtimeMetadataItem.txVersion,
                metadata: info.runtimeMetadata
            )
        }

        snapshotOperation.addDependency(runtimeMetadataOperation)

        return CompoundOperationWrapper(targetOperation: snapshotOperation, dependencies: [runtimeMetadataOperation])
    }
}
