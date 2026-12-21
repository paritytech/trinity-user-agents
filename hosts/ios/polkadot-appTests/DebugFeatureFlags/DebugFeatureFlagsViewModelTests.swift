import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("Debug Remote Config rows")
struct DebugFeatureFlagsViewModelTests {
    typealias Row = DebugFeatureFlagsViewModel.Row

    @Test("Searching keys ignores case and outer spaces, and clearing restores the original order")
    func searchAndClear() {
        let materials = makeState(.materialsEnabled, name: "materials_enabled", remote: .bool(false))
        let chains = makeState(.chainsV2, name: "chains_v2", remote: .text("materials_enabled"))
        let collectibles = makeState(.collectiblesEnabled, name: "collectibles_enabled", remote: .bool(true))
        let states = [materials, chains, collectibles]
        var content = DebugFeatureFlagsViewModel.Content(states: states)

        content.query = "  _EnaB  "
        #expect(content.matchingStates == [materials, collectibles])

        content.query = ""
        #expect(content.matchingStates == states)
    }

    @Test("Searching leaves room for keys and clearing restores the device details")
    func searchSections() {
        let materials = makeState(.materialsEnabled, name: "materials_enabled", remote: .bool(false))
        func sectionIds(_ query: String, overrides: Bool = false) -> [String] {
            var state = materials
            if overrides { state.overridden = .bool(true) }
            let sections = DebugFeatureFlagsViewModel.makeSections(
                content: .init(states: [state], query: query),
                onCopyFirebaseInstallationId: {},
                onClearOverrides: { _ in },
                onSave: { _, _ in },
                onEdit: { _, _ in }
            )
            return sections.map(\.id)
        }

        #expect(sectionIds("", overrides: true) == ["device", "reset", "values"])
        #expect(sectionIds("material", overrides: true) == ["values"])
        #expect(sectionIds("material") == ["values"])
        #expect(sectionIds("missing") == ["values"])
        #expect(sectionIds("  ") == ["device", "values"])
        #expect(sectionIds("") == ["device", "values"])
    }

    @Test("A refreshed list keeps the search and never matches a hidden value")
    func searchAfterOverride() {
        let original = makeState(
            .issueProxyApiKey,
            name: "issue_proxy_api_key",
            remote: .text("firebase-secret"),
            sensitive: true
        )
        var content = DebugFeatureFlagsViewModel.Content(states: [original], query: "proxy")
        #expect(content.matchingStates == [original])

        var updated = original
        updated.value = .text("local-secret")
        updated.overridden = updated.value
        let chains = makeState(.chainsV2, name: "chains_v2", remote: nil)
        content.states = [chains, updated]
        #expect(content.matchingStates == [updated])

        content.query = "secret"
        #expect(content.matchingStates.isEmpty)
    }

    @Test("An on/off key is switched in its row")
    func onOffKeyHasAToggle() {
        let state = makeState(.collectiblesEnabled, name: "collectibles_enabled", remote: .bool(true))

        #expect(DebugFeatureFlagsViewModel.row(for: state) == Row(description: nil, control: .toggle(isOn: true)))
    }

    /// The row has to say that an override is in effect, or a tester takes the value for the published one.
    @Test("An overridden number key shows both values and edits the one in effect")
    func overriddenNumberKeyOpensTheNumberEditor() {
        let state = makeState(
            .appUpdateMinimumBuildIos,
            name: "app_update_minimum_build_ios",
            remote: .number(1_120),
            overridden: .number(9_999)
        )

        let edit = DebugFeatureFlagsValueEdit(
            name: "app_update_minimum_build_ios",
            field: .number,
            text: "9999",
            firebaseValue: .number(1_120)
        )
        #expect(edit.editedValue("1121") == .number(1_121))
        #expect(edit.editedValue("") == nil)
        let expected = Row(description: "9999\nFirebase value: 1120", control: .editor(edit))
        #expect(DebugFeatureFlagsViewModel.row(for: state) == expected)
    }

    /// `chains_v2` runs to tens of kilobytes: the row lays out only its start, the editor gets all of it.
    @Test("A long text key shows its start and edits the whole text")
    func longTextKeyShowsItsStart() {
        let chains = String(repeating: "{\"chainId\":\n", count: 5_000)
        let state = makeState(.chainsV2, name: "chains_v2", remote: .text(chains))

        let edit = DebugFeatureFlagsValueEdit(
            name: "chains_v2",
            field: .text(sensitive: false),
            text: chains,
            firebaseValue: nil
        )
        let expected = Row(description: "{\"chainId\": {\"chainId\": {\"chainI…", control: .editor(edit))
        #expect(DebugFeatureFlagsViewModel.row(for: state) == expected)
        #expect(edit.editedValue("") == .text(""))
    }

    @Test("The blank editor cannot overwrite a sensitive value")
    func sensitiveDraftRequiresInput() {
        let state = makeState(
            .issueProxyApiKey,
            name: "issue_proxy_api_key",
            remote: .text("published-key"),
            sensitive: true
        )
        guard case let .editor(edit) = DebugFeatureFlagsViewModel.row(for: state).control else {
            Issue.record("Expected a text editor")
            return
        }

        #expect(edit.editedValue(edit.text) == nil)
        #expect(edit.editedValue(" \t\n") == nil)
        #expect(edit.editedValue(" new-key ") == .text(" new-key "))
    }

    /// The debug menu is shown on screens that get shared, so the key never appears on it.
    @Test("The sensitive key shows dots and its editor starts empty")
    func sensitiveKeyIsHidden() {
        let state = makeState(
            .issueProxyApiKey,
            name: "issue_proxy_api_key",
            remote: .text("published-key"),
            overridden: .text("typed-key"),
            sensitive: true
        )

        let edit = DebugFeatureFlagsValueEdit(
            name: "issue_proxy_api_key",
            field: .text(sensitive: true),
            text: "",
            firebaseValue: .text("published-key")
        )
        let expected = Row(description: "••••••••\nFirebase value: ••••••••", control: .editor(edit))
        #expect(DebugFeatureFlagsViewModel.row(for: state) == expected)
    }
}

private extension DebugFeatureFlagsViewModelTests {
    func makeState(
        _ key: CoreRemoteConfig,
        name: String,
        remote: CoreRemoteConfigValue?,
        overridden: CoreRemoteConfigValue? = nil,
        sensitive: Bool = false
    ) -> CoreRemoteConfigState {
        CoreRemoteConfigState(
            key: key,
            name: name,
            remote: remote,
            overridden: overridden,
            sensitive: sensitive,
            value: overridden ?? remote ?? .text("")
        )
    }
}
