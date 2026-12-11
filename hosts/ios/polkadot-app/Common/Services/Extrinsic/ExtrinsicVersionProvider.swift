import Foundation
import ChainRegistry
import ChainStore
import Operation_iOS
import os
import SubstrateMetadataHash
import SubstrateSdk
import StructuredConcurrency
import TrUAPIHost

protocol ExtrinsicVersionProviding {
    /// The version a transaction on `chainId` is built as, when it needs `required`.
    func getExtrinsicVersion(
        for chainId: ChainId,
        carrying required: RequiredTransactionExtensions
    ) async throws -> Extrinsic.Version
}

enum ExtrinsicVersionProviderError: Error {
    case metadataUnavailable(ChainId)
}

/// Asks the TrUAPI core which version a transaction is built as, from the runtime metadata the chain
/// registry stored, so the app's transactions follow the rule the core's own do. Like building a
/// transaction, it waits until the chain's runtime has synced, and it asks the core once per runtime
/// version and set of extensions. Only a fully signed flow takes V4: for a flow with unsigned
/// transactions, a V4 answer fails with ``ExtrinsicVersionError/UnsignedV4``.
final class ExtrinsicVersionProvider: @unchecked Sendable {
    typealias VersionForMetadata = (Data, [String]) throws -> ExtrinsicVersion

    private let chainRegistry: ChainRegistryProtocol
    private let metadataItemProvider: RuntimeMetadataItemProviding
    private let versionForMetadata: VersionForMetadata
    private let versions = OSAllocatedUnfairLock<[VersionKey: Extrinsic.Version]>(initialState: [:])

    init(
        chainRegistry: ChainRegistryProtocol,
        metadataItemProvider: RuntimeMetadataItemProviding,
        versionForMetadata: @escaping VersionForMetadata = { metadata, extensions in
            try extrinsicVersionForMetadata(metadata: metadata, extensions: extensions)
        }
    ) {
        self.chainRegistry = chainRegistry
        self.metadataItemProvider = metadataItemProvider
        self.versionForMetadata = versionForMetadata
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
        carrying required: RequiredTransactionExtensions
    ) async throws -> Extrinsic.Version {
        let version = try await version(for: chainId, supplied: required.supplied)

        if version == .V4, !required.takesV4 {
            throw ExtrinsicVersionError.UnsignedV4
        }

        return version
    }
}

private extension ExtrinsicVersionProvider {
    struct VersionKey: Hashable {
        let chainId: ChainId
        let specVersion: UInt32
        let supplied: [String]
    }

    func version(for chainId: ChainId, supplied: [String]) async throws -> Extrinsic.Version {
        let runtime = try await chainRegistry.getRuntimeProviderOrError(for: chainId)
            .fetchCoderFactoryOperation()
            .asyncExecute()
        let syncedKey = VersionKey(chainId: chainId, specVersion: runtime.specVersion, supplied: supplied)

        if let known = versions.withLock({ $0[syncedKey] }) {
            return known
        }

        guard let item = try await metadataItemProvider.createFetchWrapper(for: chainId).asyncExecute() else {
            throw ExtrinsicVersionProviderError.metadataUnavailable(chainId)
        }

        let version = try appVersion(of: versionForMetadata(item.metadata, supplied))
        let storedKey = VersionKey(chainId: chainId, specVersion: item.version, supplied: supplied)
        versions.withLock { $0[storedKey] = version }

        return version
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
