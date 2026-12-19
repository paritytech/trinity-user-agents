import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("Debug feature flags rows")
struct DebugFeatureFlagsViewModelTests {
    /// A switch shows what a read answers, so once an override hides the Firebase value the line under the
    /// switch is the only place a tester sees what switching back restores.
    @Test("Only an overridden flag shows what Firebase holds for it", arguments: [
        (false, true, "Firebase value: false"),
        (true, false, "Firebase value: true"),
        (nil, true, "Not in Firebase"),
        (true, nil, nil),
        (nil, nil, nil)
    ] as [(Bool?, Bool?, String?)])
    func showsFirebaseValueUnderOverriddenFlags(remote: Bool?, override: Bool?, line: String?) {
        let flag = CoreFlagState(
            flag: .materialsEnabled,
            key: "any_flag",
            remoteEnabled: remote,
            overrideEnabled: override,
            enabled: false
        )

        #expect(DebugFeatureFlagsViewModel.firebaseValue(under: flag) == line)
    }
}
