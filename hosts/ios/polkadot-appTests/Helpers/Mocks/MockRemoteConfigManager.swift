import Foundation

@testable import polkadot_app

final class MockRemoteConfigManager: RemoteConfigManaging {
    var errorToThrow: Error?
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
}
