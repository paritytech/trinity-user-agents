import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

final class TestCoreStorage {
    private let suite = UUID().uuidString
    private let defaults: UserDefaults

    init() throws {
        defaults = try #require(UserDefaults(suiteName: suite))
    }

    deinit {
        defaults.removePersistentDomain(forName: suite)
    }

    func open() -> CoreRemoteConfigStore {
        let storage = TrUAPILocalStorage.createRemoteConfigLocalStorage(defaults: defaults, storageDomain: suite)
        return CoreRemoteConfigStore.open(storage: RemoteConfigStorageBackend(storage: storage))
    }

    func runtimeStorage() -> TrUAPILocalStorage {
        TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults, storageDomain: suite)
    }
}
