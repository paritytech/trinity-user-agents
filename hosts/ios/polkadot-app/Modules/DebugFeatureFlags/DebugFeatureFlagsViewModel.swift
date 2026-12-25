import PolkadotUI
import SwiftUI
import TrUAPIHost

enum DebugFeatureFlagsViewModel {
    struct Content {
        var environment = ""
        var firebaseInstallationId: String?
        var states: [CoreRemoteConfigState] = []
        var query = ""

        var trimmedQuery: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

        var matchingStates: [CoreRemoteConfigState] {
            let search = trimmedQuery
            guard !search.isEmpty else { return states }

            return states.filter { $0.name.range(of: search, options: .caseInsensitive) != nil }
        }
    }

    /// What a key's row says under its name, and the control that changes the key's value.
    struct Row: Equatable {
        enum Control: Equatable {
            case toggle(isOn: Bool)
            case editor(DebugFeatureFlagsValueEdit)
        }

        let description: String?
        let control: Control
    }

    static func makeSections(
        content: Content,
        onCopyFirebaseInstallationId: @escaping () -> Void,
        onClearOverrides: @escaping (Int) -> Void,
        onSave: @escaping (CoreRemoteConfig, CoreRemoteConfigValue) -> Void,
        onEdit: @escaping (DebugFeatureFlagsValueEdit, @escaping (CoreRemoteConfigValue) -> Void) -> Void
    ) -> [SettingsViewLayout.Section] {
        let matches = content.matchingStates
        let values = SettingsViewLayout.Section(
            id: "values",
            header: matches.isEmpty && !content.states.isEmpty
                ? String(localized: "No matching keys")
                : "Restart the app if a change does not show",
            items: matches.map { state in
                item(for: state, onSave: { onSave(state.key, $0) }, onEdit: onEdit)
            }
        )
        guard content.trimmedQuery.isEmpty else { return [values] }

        var sections = [deviceSection(content, onCopy: onCopyFirebaseInstallationId)]
        let count = content.states.filter { $0.overridden != nil }.count
        if count > 0 {
            let item = DSMenuListItem(
                id: "clearOverrides",
                title: String(localized: "Clear all overrides (\(count))"),
                style: .attention,
                action: { onClearOverrides(count) }
            )
            sections.append(SettingsViewLayout.Section(id: "reset", header: nil, items: [item]))
        }
        sections.append(values)
        return sections
    }

    static func row(for state: CoreRemoteConfigState) -> Row {
        switch state.value {
        case let .bool(isOn): Row(description: firebaseValue(under: state), control: .toggle(isOn: isOn))
        case .number: editorRow(for: state, field: .number)
        case .text: editorRow(for: state, field: .text(sensitive: state.sensitive))
        }
    }
}

private extension DebugFeatureFlagsViewModel {
    static let previewLength = 32

    static func deviceSection(_ content: Content, onCopy: @escaping () -> Void) -> SettingsViewLayout.Section {
        SettingsViewLayout.Section(
            id: "device",
            header: nil,
            items: [
                DSMenuListItem(
                    id: "firebaseInstallationId",
                    title: "Firebase installation ID",
                    description: content.firebaseInstallationId,
                    action: content.firebaseInstallationId.map { _ in onCopy }
                ),
                DSMenuListItem(
                    id: "environment",
                    title: "Environment",
                    rightSlot: .labelOnly(content.environment)
                )
            ]
        )
    }

    static func item(
        for state: CoreRemoteConfigState,
        onSave: @escaping (CoreRemoteConfigValue) -> Void,
        onEdit: @escaping (DebugFeatureFlagsValueEdit, @escaping (CoreRemoteConfigValue) -> Void) -> Void
    ) -> DSMenuListItem {
        let row = Self.row(for: state)

        switch row.control {
        case let .toggle(isOn):
            return DSMenuListItem(
                id: state.name,
                title: state.name,
                description: row.description,
                rightSlot: .toggle(Binding(get: { isOn }, set: { onSave(.bool($0)) }))
            )
        case let .editor(edit):
            return DSMenuListItem(
                id: state.name,
                title: state.name,
                description: row.description,
                rightSlot: .chevron,
                action: { onEdit(edit, onSave) }
            )
        }
    }

    static func editorRow(for state: CoreRemoteConfigState, field: DebugFeatureFlagsValueEdit.Field) -> Row {
        let edit = DebugFeatureFlagsValueEdit(
            name: state.name,
            field: field,
            text: state.sensitive ? "" : text(of: state.value),
            firebaseValue: state.overridden == nil ? nil : state.remote
        )
        let description = [preview(of: state.value, sensitive: state.sensitive), firebaseValue(under: state)]
            .compactMap(\.self)
            .joined(separator: "\n")

        return Row(description: description, control: .editor(edit))
    }

    /// What Firebase holds for a key whose override hides it.
    static func firebaseValue(under state: CoreRemoteConfigState) -> String? {
        guard state.overridden != nil else { return nil }

        return state.remote.map { "Firebase value: \(preview(of: $0, sensitive: state.sensitive))" }
            ?? "Not in Firebase"
    }

    /// One short line: a sensitive value as dots, and only the start of a long one.
    static func preview(of value: CoreRemoteConfigValue, sensitive: Bool) -> String {
        let text = text(of: value)
        guard !text.isEmpty else { return "Empty" }
        guard !sensitive else { return String(repeating: "•", count: 8) }

        let start = text.prefix(previewLength)
        let line = String(start.map { $0.isNewline ? " " : $0 })
        return start.endIndex == text.endIndex ? line : line + "…"
    }

    static func text(of value: CoreRemoteConfigValue) -> String {
        switch value {
        case let .bool(isOn): String(isOn)
        case let .number(number): String(number)
        case let .text(text): text
        }
    }
}
