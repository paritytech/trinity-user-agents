import Foundation

@testable import polkadot_app

@MainActor
final class RecordingNoticeWireframe: StackNoticeWireframeProtocol {
    enum Event: Equatable {
        case shown(LocalizedStringResource)
        case hidden
    }

    private(set) var events: [Event] = []
    private var onClose: (() -> Void)?

    func show(_ message: LocalizedStringResource, onClose: @escaping () -> Void) {
        events.append(.shown(message))
        self.onClose = onClose
    }

    func hide() {
        events.append(.hidden)
    }

    func simulateClose() {
        onClose?()
    }
}
