import TrUAPIHost
@testable import polkadot_app

@MainActor
final class RecordingNoticeWireframe: StackNoticeWireframeProtocol {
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

    func simulateClose() {
        onClose?()
    }
}
