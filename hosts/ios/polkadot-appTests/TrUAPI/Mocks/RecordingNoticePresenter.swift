import TrUAPIHost
@testable import polkadot_app

@MainActor
final class RecordingNoticePresenter: StackNoticeInteractorOutputProtocol {
    let changes = StateChangeSignal()

    private(set) var statuses: [StackStatus] = []
    private(set) var activations = 0

    func didReceive(status: StackStatus) {
        statuses.append(status)
        changes.signal()
    }

    func didBecomeActive() {
        activations += 1
        changes.signal()
    }
}
