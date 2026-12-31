import Foundation
import TrUAPIHost

@testable import polkadot_app

final class TestCoreStorage {
    private let temporaryDefaults: TemporaryDefaults

    init() throws {
        temporaryDefaults = try TemporaryDefaults()
    }

    func open() -> CoreRemoteConfigStore {
        let storage = TrUAPILocalStorage.createCoreLocalStorage(defaults: temporaryDefaults.defaults)
        return CoreRemoteConfigStore.open(storage: CoreStorageBackend(storage: storage))
    }
}
