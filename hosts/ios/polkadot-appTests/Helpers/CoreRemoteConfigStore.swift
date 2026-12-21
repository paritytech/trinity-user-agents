import Foundation
import TrUAPIHost

@testable import polkadot_app

/// A Remote Config store on a core database of its own.
func makeCoreRemoteConfig(overrides: CoreRemoteConfigOverrides = .ignored) -> AppCoreRemoteConfig {
    AppCoreRemoteConfig(
        databaseDirectory: FileManager.default.temporaryDirectory
            .appendingPathComponent(UUID().uuidString, isDirectory: true),
        overrides: overrides
    )
}
