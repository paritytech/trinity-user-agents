@testable import polkadot_app

final class RecordingStackImportInteractor: StackImportInteractorInputProtocol {
    var hasOffer = true
    var confirmError: Error?
    private let events: StackImportEvents

    init(events: StackImportEvents) {
        self.events = events
    }

    func importStack(link: String) { events.record(.imported(link: link)) }
    func cancel() { events.record(.cancelled) }
    func decline() { events.record(.declined) }

    func confirm() throws -> Bool {
        if let confirmError { throw confirmError }
        if hasOffer { events.record(.picked) }
        return hasOffer
    }
}
