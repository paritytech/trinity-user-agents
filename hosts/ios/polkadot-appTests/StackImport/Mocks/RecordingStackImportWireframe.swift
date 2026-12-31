@testable import polkadot_app

@MainActor
final class RecordingStackImportWireframe: StackImportWireframeProtocol {
    private let events: StackImportEvents
    private var onConfirm: (() -> Void)?
    private var onCancel: (() -> Void)?
    private(set) var question: String?
    private(set) var message: String?

    init(events: StackImportEvents) {
        self.events = events
    }

    func simulateConfirm() {
        onConfirm?()
    }

    func simulateCancel() {
        onCancel?()
    }

    func showProgress(onCancel: @escaping () -> Void) {
        self.onCancel = onCancel
    }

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

    func showMessage(title _: String, message: String?) {
        self.message = message
    }

    func closeApp() { events.record(.closedApp) }
}
