import Foundation
import Operation_iOS
import ChainRegistry
import TrUAPIHost

protocol StackChainsSourceProtocol: AnyObject {
    func asyncWaitChains() -> CompoundOperationWrapper<[RemoteChainModel]>
}

/// Remote Config's chain list with each stack chain's entry filled in from the stack, so the wallet reaches a chain on
/// the same nodes the core uses. Each chain's native token and address prefix, and the payment asset, are as the core
/// read them from the stack's chains. Without stack services the list stays as Remote Config holds it.
final class StackChainsSource: StackChainsSourceProtocol {
    // The facade holds the chain registry that holds this source.
    private unowned let remoteConfig: RemoteConfigManaging
    private let stackServices: StackServicesStoreProtocol
    private let databaseDirectory: () throws -> String
    private let chainCaches: StackChainCachesProtocol
    private let operationQueue: OperationQueue

    /// `databaseDirectory` is the directory the core keeps its database in, where it keeps what it read of the
    /// payment asset and the chains' native tokens and address prefixes.
    init(
        remoteConfig: RemoteConfigManaging,
        stackServices: StackServicesStoreProtocol,
        databaseDirectory: @escaping () throws -> String,
        chainCaches: StackChainCachesProtocol,
        operationQueue: OperationQueue
    ) {
        self.remoteConfig = remoteConfig
        self.stackServices = stackServices
        self.databaseDirectory = databaseDirectory
        self.chainCaches = chainCaches
        self.operationQueue = operationQueue
    }

    func asyncWaitChains() -> CompoundOperationWrapper<[RemoteChainModel]> {
        let services = stackServices.services()
        let configWrapper = remoteConfig.asyncWaitChainConfig()
        let decodeOperation = ClosureOperation<[RemoteChainModel]> { [databaseDirectory] in
            let config = try configWrapper.targetOperation.extractNoCancellableResultData()
            let chains = try Self.chainConfig(
                config,
                takingStackChainsFrom: services,
                databaseDirectory: databaseDirectory
            )
            return try JSONDecoder().decode([RemoteChainModel].self, from: chains)
        }
        decodeOperation.addDependency(configWrapper.targetOperation)

        // The sync keeps the chains it has when this read fails, so drop the caches only after the chains decode, and
        // fail the read when the drop fails.
        let dropWrapper = OperationCombiningService<Void>.compoundNonOptionalWrapper(
            operationQueue: operationQueue
        ) { [chainCaches] in
            _ = try decodeOperation.extractNoCancellableResultData()
            return chainCaches.dropCaches(ofChainsIn: services?.chains ?? [])
        }
        dropWrapper.addDependency(operations: [decodeOperation])

        let chainsOperation = ClosureOperation<[RemoteChainModel]> {
            try dropWrapper.targetOperation.extractNoCancellableResultData()
            return try decodeOperation.extractNoCancellableResultData()
        }
        chainsOperation.addDependency(dropWrapper.targetOperation)

        return dropWrapper
            .insertingHead(operations: configWrapper.allOperations + [decodeOperation])
            .insertingTail(operation: chainsOperation)
    }
}

enum StackChainsSourceError: Error {
    case configNotUtf8
}

private extension StackChainsSource {
    static func chainConfig(
        _ config: Data,
        takingStackChainsFrom services: StackServices?,
        databaseDirectory: () throws -> String
    ) throws -> Data {
        guard let services else {
            return config
        }
        guard let configText = String(bytes: config, encoding: .utf8) else {
            throw StackChainsSourceError.configNotUtf8
        }
        let chains = try services.chainConfig(config: configText, databaseDirectory: databaseDirectory())
        return Data(chains.utf8)
    }
}
