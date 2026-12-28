@testable import polkadot_app

@MainActor
final class RecordingStackImportWireframe: StackImportWireframeProtocol {
    private let events: StackImportEvents
    private var onConfirm: (() -> Void)?
    private var onCancel: (() -> Void)?
    private(set) var question: String?

    init(events: StackImportEvents) {
        self.events = events
    }

    func simulateConfirm() {
        onConfirm?()
    }

    func simulateCancel() {
        onCancel?()
    }

    func showProgress(onCancel _: @escaping () -> Void) {}

    func showQuestion(
        title _: String,
        message: String,
        confirmTitle _: String,
        onConfirm: @escaping () -> Void,
        onCancel: @escaping () -> Void
    ) {
        question = message
        self.onConfirm = onConfirm
        self.onCancel = onCancel
    }

    func showMessage(title _: String, message _: String?) {}
    func closeApp() { events.record(.closedApp) }
}
