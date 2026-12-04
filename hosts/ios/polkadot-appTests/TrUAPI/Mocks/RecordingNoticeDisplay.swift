import TrUAPIHost
@testable import polkadot_app

/// Records the notices shown and hidden, and lets a test close one as the user would.
@MainActor
final class RecordingNoticeDisplay: StackNoticeDisplaying {
    enum Event: Equatable {
        case shown(StackNotice)
        case hidden
    }

    private(set) var events: [Event] = []
    private var onClose: (() -> Void)?

    func show(_ notice: StackNotice, onClose: @escaping () -> Void) {
        events.append(.shown(notice))
        self.onClose = onClose
    }

    func hide() {
        events.append(.hidden)
    }

    func closeByUser() {
        onClose?()
    }
}
