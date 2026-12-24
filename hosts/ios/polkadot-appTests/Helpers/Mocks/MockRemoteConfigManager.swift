import Foundation
import ChainRegistry

@testable import polkadot_app

final class MockRemoteConfigManager: RemoteConfigManaging {
    var errorToThrow: Error?
    var collectiblesEnabled = false
    var txExtensionVersions: [ChainModel.Id: UInt8] = [:]
    var hangs = false
    private(set) var fetchCallCount = 0
    var remoteConfig = RemoteAppConfig(
        isFetched: true,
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
}
