import SwiftUI
import UIKit

/// A plain text field for a value of any length.
struct DebugFeatureFlagsTextView: UIViewRepresentable {
    @Binding var text: String

    func makeCoordinator() -> Coordinator {
        Coordinator(text: $text)
    }

    func makeUIView(context: Context) -> UITextView {
        // `TextEditor` shows a JSON document of a hundred kilobytes on one line as a blank field. A TextKit 1
        // view draws it.
        let view = UITextView(usingTextLayoutManager: false)
        view.delegate = context.coordinator
        view.font = .preferredFont(forTextStyle: .body)
        view.backgroundColor = .clear
        view.autocapitalizationType = .none
        view.autocorrectionType = .no
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.text = text
        return view
    }

    func updateUIView(_ view: UITextView, context _: Context) {
        guard view.text != text else { return }

        view.text = text
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        @Binding private var text: String

        init(text: Binding<String>) {
            _text = text
        }

        func textViewDidChange(_ textView: UITextView) {
            text = textView.text
        }
    }
}
