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
}

extension MockRemoteConfigManager: StackChainsSourceProtocol {
    func asyncWaitChains() -> CompoundOperationWrapper<[RemoteChainModel]> {
        if let error = errorToThrow {
            return CompoundOperationWrapper.createWithError(error)
        }
        return CompoundOperationWrapper.createWithResult(chainsToReturn)
    }
}
