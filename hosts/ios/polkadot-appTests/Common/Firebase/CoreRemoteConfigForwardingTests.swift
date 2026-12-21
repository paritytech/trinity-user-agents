import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("Remote Config values forwarded to the core")
struct CoreRemoteConfigForwardingTests {
    /// Each forward replaces everything the core held, and the core reads a key it holds nothing for as
    /// not configured. A key Firebase lacks must therefore be left out, not sent as an empty string.
    @Test("Only the keys the core declares and Firebase holds are forwarded")
    func forwardsDeclaredKeysFirebaseHolds() {
        let store = makeCoreRemoteConfig().store
        let firebase = [
            "collectibles_enabled": "true",
            "app_update_minimum_build_ios": "1120",
            "identity_backend_url": "",
            "unknown_to_the_core": "dropped"
        ]

        store.forwardRemoteValues { firebase[$0] }

        let held = Dictionary(uniqueKeysWithValues: store.states().compactMap { state in
            state.remote.map { (state.name, $0) }
        })
        let expected: [String: CoreRemoteConfigValue] = [
            "collectibles_enabled": .bool(true),
            "app_update_minimum_build_ios": .number(1_120),
            "identity_backend_url": .text("")
        ]
        #expect(held == expected)
    }
}
