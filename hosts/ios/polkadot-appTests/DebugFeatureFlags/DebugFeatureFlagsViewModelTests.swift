import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("Debug Remote Config rows")
struct DebugFeatureFlagsViewModelTests {
    @Test("The API key stays hidden and a blank edit cannot overwrite it")
    func sensitiveKeyIsHidden() {
        let state = CoreRemoteConfigState(
            key: .issueProxyApiKey,
            name: "issue_proxy_api_key",
            remote: .text("published-key"),
            overridden: .text("typed-key"),
            sensitive: true,
            value: .text("typed-key")
        )

        let row = DebugFeatureFlagsViewModel.row(for: state)
        guard case let .editor(edit) = row.control else {
            Issue.record("Expected a text editor")
            return
        }

        #expect(row.description == "••••••••\nFirebase value: ••••••••")
        #expect(edit.text.isEmpty)
        #expect(edit.editedValue(" \t\n") == nil)
        #expect(edit.editedValue(" new-key ") == .text(" new-key "))
    }
}
