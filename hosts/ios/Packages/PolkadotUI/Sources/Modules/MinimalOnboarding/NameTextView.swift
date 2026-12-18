import UIKit

/// Takes the keyboard a moment after it first arrives on screen, so the screen opens ready for typing, and hands every
/// edit to `onReplace` instead of changing its own text.
final class NameTextView: UITextView {
    var coordinator: UsernameTextView.Coordinator?
    var onReplace: ((NameTextView, NSRange, String) -> Void)?

    private var arrived = false

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil, !arrived else { return }
        arrived = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) { [weak self] in
            self?.becomeFirstResponder()
        }
    }

    override func insertText(_ text: String) {
        onReplace?(self, selectedRange, text)
    }

    override func deleteBackward() {
        let range = selectedRange.length > 0 || selectedRange.location == 0
            ? selectedRange
            : NSRange(location: selectedRange.location - 1, length: 1)
        onReplace?(self, range, "")
    }

    override func paste(_: Any?) {
        guard let text = UIPasteboard.general.string else { return }
        onReplace?(self, selectedRange, text)
    }
}
