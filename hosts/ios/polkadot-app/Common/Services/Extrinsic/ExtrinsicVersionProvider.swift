import Foundation
import ChainRegistry
import Operation_iOS
import os
import SubstrateMetadataHash
import SubstrateSdk
import StructuredConcurrency
import TrUAPIHost

protocol ExtrinsicVersionProviding {
    func getExtrinsicVersion(
        for chainId: ChainId,
        building transaction: HostTransaction
    ) async throws -> Extrinsic.Version
}

enum ExtrinsicVersionProviderError: Error {
    case metadataUnavailable(ChainId)
}

/// Asks the TrUAPI core which version a transaction is built as, from the runtime metadata the chain
/// registry stored, so the app's transactions follow the rule the core's own do. Like building a
/// transaction, it waits until the chain's runtime has synced, and it asks the core once per runtime
/// version and kind of transaction. The core refuses V4 for a kind that is not always signed, with
/// ``ExtrinsicVersionError/UnsignedV4``.
final class ExtrinsicVersionProvider: @unchecked Sendable {
    private let chainRegistry: ChainRegistryProtocol
    private let metadataItemProvider: RuntimeMetadataItemProviding
    private let versionChooser: ExtrinsicVersionChoosing
    private let versions = OSAllocatedUnfairLock<[VersionKey: Extrinsic.Version]>(initialState: [:])

    init(
        chainRegistry: ChainRegistryProtocol,
        metadataItemProvider: RuntimeMetadataItemProviding,
        versionChooser: ExtrinsicVersionChoosing = CoreExtrinsicVersionChooser()
    ) {
        self.chainRegistry = chainRegistry
        self.metadataItemProvider = metadataItemProvider
        self.versionChooser = versionChooser
    }

    convenience init(chainRegistry: ChainRegistryProtocol, substrateStorageFacade: StorageFacadeProtocol) {
        self.init(
            chainRegistry: chainRegistry,
            metadataItemProvider: RuntimeMetadataItemProvider(
                runtimeMetadataRepositoryFactory: RuntimeMetadataRepositoryFactory(
                    storageFacade: substrateStorageFacade
                )
            )
        )
    }
}

extension ExtrinsicVersionProvider: ExtrinsicVersionProviding {
    func getExtrinsicVersion(
        for chainId: ChainId,
        building transaction: HostTransaction
    ) async throws -> Extrinsic.Version {
        let runtime = try await chainRegistry.getRuntimeProviderOrError(for: chainId)
            .fetchCoderFactoryOperation()
            .asyncExecute()
        let syncedKey = VersionKey(chainId: chainId, specVersion: runtime.specVersion, transaction: transaction)

        if let known = versions.withLock({ $0[syncedKey] }) {
            return known
        }

        guard let item = try await metadataItemProvider.createFetchWrapper(for: chainId).asyncExecute() else {
            throw ExtrinsicVersionProviderError.metadataUnavailable(chainId)
        }

        let version = try appVersion(
            of: versionChooser.extrinsicVersion(for: transaction, metadata: item.metadata)
        )
        let storedKey = VersionKey(chainId: chainId, specVersion: item.version, transaction: transaction)
        versions.withLock { $0[storedKey] = version }

        return version
    }
}

private extension ExtrinsicVersionProvider {
    struct VersionKey: Hashable {
        let chainId: ChainId
        let specVersion: UInt32
        let transaction: HostTransaction
    }

    func appVersion(of version: ExtrinsicVersion) -> Extrinsic.Version {
        switch version {
        case .v4:
            return .V4
        case let .v5(extensionVersion):
            return .V5(extensionVersion: extensionVersion)
        }
    }
}
