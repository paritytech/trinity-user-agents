@testable import polkadot_app

final class RecordingStackImportInteractor: StackImportInteractorInputProtocol {
    var hasOffer = true
    private let events: StackImportEvents

    init(events: StackImportEvents) {
        self.events = events
    }

    func importStack(link: String) { events.record(.imported(link: link)) }
    func cancel() { events.record(.cancelled) }

    func confirm() -> Bool {
        if hasOffer { events.record(.picked) }
        return hasOffer
    }
}
