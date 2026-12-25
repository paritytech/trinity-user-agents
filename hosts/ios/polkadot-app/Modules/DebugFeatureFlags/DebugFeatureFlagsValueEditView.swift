import SwiftUI
import TrUAPIHost

/// A number or text key's value as its editor starts with it.
struct DebugFeatureFlagsValueEdit: Equatable {
    enum Field: Equatable {
        case number
        case text(sensitive: Bool)
    }

    let name: String
    let field: Field
    let text: String
    /// Set while an override hides a value Firebase holds, so the editor can put that value back.
    let firebaseValue: CoreRemoteConfigValue?

    func editedValue(_ draft: String) -> CoreRemoteConfigValue? {
        switch field {
        case .number: Int64(draft).map(CoreRemoteConfigValue.number)
        case let .text(sensitive): sensitive && draft.allSatisfy(\.isWhitespace) ? nil : .text(draft)
        }
    }
}

struct DebugFeatureFlagsValueEditView: View {
    let edit: DebugFeatureFlagsValueEdit
    let onSave: (CoreRemoteConfigValue) -> Void

    @State private var text: String
    @Environment(\.dismiss) private var dismiss

    init(edit: DebugFeatureFlagsValueEdit, onSave: @escaping (CoreRemoteConfigValue) -> Void) {
        self.edit = edit
        self.onSave = onSave
        _text = State(initialValue: edit.text)
    }

    var body: some View {
        Form {
            Section {
                field
            } header: {
                Text(edit.name)
                    .textCase(nil)
            }
            if let firebaseValue = edit.firebaseValue {
                Section {
                    Button("Use Firebase value") { save(firebaseValue) }
                }
            }
        }
        .navigationTitle("Edit value")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                let editedValue = edit.editedValue(text)
                Button("Save") {
                    if let editedValue { save(editedValue) }
                }
                .disabled(editedValue == nil)
            }
        }
    }
}

private extension DebugFeatureFlagsValueEditView {
    @ViewBuilder
    var field: some View {
        switch edit.field {
        case .number:
            TextField("Whole number", text: $text)
                .keyboardType(.numbersAndPunctuation)
        case .text:
            DebugFeatureFlagsTextView(text: $text)
                .frame(height: 320)
        }
    }

    func save(_ value: CoreRemoteConfigValue) {
        onSave(value)
        dismiss()
    }
}
