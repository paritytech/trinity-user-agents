import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("Remote Config on/off values")
struct RemoteFlagOnOffValuesTests {
    /// Firebase's own boolean reading also takes `1` and `yes` as on. A flag must only follow a value written
    /// as a switch, the rule the Android host applies too.
    @Test("Only values written exactly as true or false are forwarded to the core")
    func forwardsOnlyStrictTrueAndFalse() {
        let flags = RemoteFlag.onOffValues(in: [
            "off_switch": "false",
            "on_switch": "true",
            "numeric_switch": "1",
            "worded_switch": "yes",
            "shouted_switch": "TRUE",
            "identity_backend_url": "https://example.invalid",
            "unset_value": ""
        ])

        let expected = [
            RemoteFlag(key: "off_switch", enabled: false),
            RemoteFlag(key: "on_switch", enabled: true)
        ]
        #expect(flags.sorted { $0.key < $1.key } == expected)
    }
}
