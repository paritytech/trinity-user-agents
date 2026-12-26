@testable import polkadot_app

/// What the import's presenter asked of its interactor and wireframe, in order.
final class StackImportEvents {
    enum Event: Equatable {
        case imported(link: String)
        case picked
        case closedApp
    }

    fileprivate(set) var all: [Event] = []
}

final class RecordingStackImportInteractor: StackImportInteractorInputProtocol {
    var hasOffer = true
    private let events: StackImportEvents

    init(events: StackImportEvents) {
        self.events = events
    }

    func importStack(link: String) { events.all.append(.imported(link: link)) }
    func cancel() {}

    func confirm() -> Bool {
        if hasOffer { events.all.append(.picked) }
        return hasOffer
    }
}

@MainActor
final class RecordingStackImportWireframe: StackImportWireframeProtocol {
    private let events: StackImportEvents
    private var onConfirm: (() -> Void)?

    init(events: StackImportEvents) {
        self.events = events
    }

    func simulateConfirm() {
        onConfirm?()
    }

    func showProgress(onCancel _: @escaping () -> Void) {}

    func showQuestion(
        title _: String,
        message _: String,
        confirmTitle _: String,
        onConfirm: @escaping () -> Void,
        onCancel _: @escaping () -> Void
    ) {
        self.onConfirm = onConfirm
    }

    func showMessage(title _: String, message _: String?) {}
    func closeApp() { events.all.append(.closedApp) }
}
