import SwiftUI
import TrUAPIHost

/// A number or text key's value as its editor starts with it.
struct DebugFeatureFlagsValueEdit: Equatable {
    enum Field: Equatable {
        case number
        case text
    }

    let name: String
    let field: Field
    let text: String
    /// Set while an override hides a value Firebase holds, so the editor can put that value back.
    let firebaseValue: CoreRemoteConfigValue?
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
        NavigationStack {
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
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        if let editedValue { save(editedValue) }
                    }
                    .disabled(editedValue == nil)
                }
            }
        }
    }
}

private extension DebugFeatureFlagsValueEditView {
    var editedValue: CoreRemoteConfigValue? {
        switch edit.field {
        case .number: Int64(text).map(CoreRemoteConfigValue.number)
        case .text: .text(text)
        }
    }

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
