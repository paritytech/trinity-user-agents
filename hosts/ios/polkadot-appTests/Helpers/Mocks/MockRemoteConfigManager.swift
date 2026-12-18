import Foundation
import Operation_iOS
import ChainRegistry

@testable import polkadot_app

final class MockRemoteConfigManager: RemoteConfigManaging {
    var chainsToReturn: [RemoteChainModel] = []
    /// Bytes `syncedChainConfig` returns in place of `chainsToReturn` as JSON.
    var chainConfigToReturn: Data?
    var errorToThrow: Error?
    var collectiblesEnabled = false
    var txExtensionVersions: [ChainModel.Id: UInt8] = [:]
    var hangs = false
    private var heldChains: [RemoteChainModel]?
    private let heldChainsRelease = AsyncStream<Void>.makeStream()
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

    func syncedChainConfig() -> Data {
        chainConfigToReturn ?? (try? JSONEncoder().encode(chainsToReturn)) ?? Data()
    }

    func asyncWaitW3sMerchants<T: Decodable>() -> CompoundOperationWrapper<T> {
        CompoundOperationWrapper.createWithError(NSError(domain: "mock", code: 0))
    }

    /// Holds the next `chains()` read until `releaseHeldChainsRead()`. The held read returns the chains listed when
    /// the hold was set, as a sync that read the chain config before a change does.
    func holdNextChainsRead() {
        heldChains = chainsToReturn
    }

    func releaseHeldChainsRead() {
        heldChainsRelease.continuation.yield()
    }
}

extension MockRemoteConfigManager: StackChainsSourceProtocol {
    func chains() async throws -> [RemoteChainModel] {
        if let error = errorToThrow {
            throw error
        }
        guard let held = heldChains else {
            return chainsToReturn
        }
        heldChains = nil
        for await _ in heldChainsRelease.stream {
            break
        }
        return held
    }
}
