import TrUAPIHost

@testable import polkadot_app

@MainActor
final class RecordingStackImportPresenter: StackImportInteractorOutputProtocol {
    enum Event: Equatable {
        case offer(StackImport)
        case newAddress(StackImport)
        case runningStack
        case failure
    }

    private(set) var events: [Event] = []
    private let changes = StateChangeSignal()

    func waitForEvent() async {
        await changes.wait { !events.isEmpty }
    }

    func didOffer(_ stack: StackImport, isNewAddress: Bool) {
        record(isNewAddress ? .newAddress(stack) : .offer(stack))
    }

    func didFindRunningStack() { record(.runningStack) }
    func didFail(with _: Error) { record(.failure) }

    private func record(_ event: Event) {
        events.append(event)
        changes.signal()
    }
}
