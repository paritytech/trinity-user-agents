import Foundation
import Operation_iOS
import ChainRegistry

@testable import polkadot_app

final class MockRemoteConfigManager: RemoteConfigManaging {
    var chainsToReturn: [RemoteChainModel] = []
    /// Bytes `asyncWaitChainConfig` returns in place of `chainsToReturn` as JSON.
    var chainConfigToReturn: Data?
    var errorToThrow: Error?
    var collectiblesEnabled = false
    var txExtensionVersions: [ChainModel.Id: UInt8] = [:]
    var hangs = false
    /// Holds the next `asyncWaitChains` read until `releaseHeldChainsRead()`. The read still returns the chains
    /// listed when it started, as a sync that read the chain config before a change does.
    var holdsNextChainsRead = false
    private let heldChainsRead = DispatchSemaphore(value: 0)
    private(set) var fetchCallCount = 0
    var remoteConfig = RemoteAppConfig(
        hasChains: true,
        paymentAsset: nil,
        appSharingUrl: nil,
        coinagePrivacyConfig: nil
    )

    func fetchRemoteConfigValues() {
        fetchCallCount += 1
    }

    func asyncWaitRemoteConfig() async throws -> RemoteAppConfig {
        if hangs {
            try await Task.sleep(for: .seconds(10_000))
        }
        if let error = errorToThrow {
            throw error
        }
        return remoteConfig
    }

    func syncedCollectiblesEnabled() -> Bool {
        collectiblesEnabled
    }

    func syncedTxExtensionVersions() -> [ChainModel.Id: UInt8] {
        txExtensionVersions
    }

    func asyncWaitChainConfig() -> CompoundOperationWrapper<Data> {
        if let error = errorToThrow {
            return CompoundOperationWrapper.createWithError(error)
        }
        if let chainConfigToReturn {
            return CompoundOperationWrapper.createWithResult(chainConfigToReturn)
        }
        do {
            return try CompoundOperationWrapper.createWithResult(JSONEncoder().encode(chainsToReturn))
        } catch {
            return CompoundOperationWrapper.createWithError(error)
        }
    }

    func asyncWaitW3sMerchants<T: Decodable>() -> CompoundOperationWrapper<T> {
        CompoundOperationWrapper.createWithError(NSError(domain: "mock", code: 0))
    }

    func releaseHeldChainsRead() {
        heldChainsRead.signal()
    }
}

extension MockRemoteConfigManager: StackChainsSourceProtocol {
    func asyncWaitChains() -> CompoundOperationWrapper<[RemoteChainModel]> {
        if let error = errorToThrow {
            return CompoundOperationWrapper.createWithError(error)
        }
        guard holdsNextChainsRead else {
            return CompoundOperationWrapper.createWithResult(chainsToReturn)
        }
        holdsNextChainsRead = false
        let chains = chainsToReturn
        let read = ClosureOperation<[RemoteChainModel]> { [heldChainsRead] in
            heldChainsRead.wait()
            return chains
        }
        return CompoundOperationWrapper(targetOperation: read)
    }
}
