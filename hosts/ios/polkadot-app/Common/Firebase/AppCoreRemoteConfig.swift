import Foundation
import TrUAPIHost

/// Hands the core runtime the Remote Config store this process opened, so both work on one core database.
protocol CoreRemoteConfigStoreProviding: AnyObject, Sendable {
    /// Throws when the core database directory could not be prepared.
    func runtimeStore() throws -> CoreRemoteConfigStore
}

/// The process's one `CoreRemoteConfigStore`, opened on the core database directory.
final class AppCoreRemoteConfig: Sendable {
    static let shared = AppCoreRemoteConfig(
        databaseDirectory: URL.applicationSupportDirectory.appendingPathComponent("truapi", isDirectory: true),
        overrides: debugMenuOverrides
    )

    // The debug menu sets the overrides, and only these builds have it.
    #if TESTNET_FEATURE
        private static let debugMenuOverrides = CoreRemoteConfigOverrides.accepted
    #else
        private static let debugMenuOverrides = CoreRemoteConfigOverrides.ignored
    #endif

    let store: CoreRemoteConfigStore
    private let directoryPreparation: Result<Void, Error>

    init(databaseDirectory: URL, overrides: CoreRemoteConfigOverrides) {
        directoryPreparation = Result { try Self.prepare(databaseDirectory) }
        store = CoreRemoteConfigStore.open(databaseDirectory: databaseDirectory.path, overrides: overrides)
    }
}

extension AppCoreRemoteConfig: CoreRemoteConfigStoreProviding {
    func runtimeStore() throws -> CoreRemoteConfigStore {
        try directoryPreparation.get()
        return store
    }
}

private extension AppCoreRemoteConfig {
    /// Created if needed and excluded from backup: a durable-transaction ledger restored onto another
    /// device would act on transactions that already settled.
    static func prepare(_ databaseDirectory: URL) throws {
        var directory = databaseDirectory
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try directory.setResourceValues(values)
    }
}

extension CoreRemoteConfigStoreProtocol {
    /// Forwards the string `firebaseValue` answers for each key the core declares. A key it answers nil for
    /// is left out, so the core holds no Firebase value for it.
    func forwardRemoteValues(_ firebaseValue: (_ name: String) -> String?) {
        let values = states().compactMap { state in
            firebaseValue(state.name).map { CoreRemoteConfigRawValue(name: state.name, raw: $0) }
        }
        setRemoteValues(values: values)
    }

    func isOn(_ key: CoreRemoteConfig) -> Bool {
        if case let .bool(isOn) = value(key: key) { isOn } else { false }
    }

    func number(_ key: CoreRemoteConfig) -> Int64 {
        if case let .number(number) = value(key: key) { number } else { 0 }
    }

    func text(_ key: CoreRemoteConfig) -> String {
        if case let .text(text) = value(key: key) { text } else { "" }
    }
}
