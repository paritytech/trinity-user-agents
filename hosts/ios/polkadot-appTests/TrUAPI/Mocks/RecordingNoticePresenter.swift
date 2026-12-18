import TrUAPIHost
@testable import polkadot_app

@MainActor
final class RecordingNoticePresenter: StackNoticePresenterProtocol {
    private(set) var statuses: [StackStatus] = []

    func update(to status: StackStatus) {
        statuses.append(status)
    }
}
