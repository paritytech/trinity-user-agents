import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct AppStackHostBridgeTests {
    /// The core reports each status from its own thread, and the user has to end up with the notice of the last
    /// one, so the presenter gets each status in the order the core reported them.
    @Test(.timeLimit(.minutes(1)))
    func theStatusesReachThePresenterInTheOrderTheCoreReportedThem() async {
        let presenter = RecordingNoticePresenter()
        let interactor = makeStackNoticeInteractor()
        interactor.presenter = presenter
        interactor.setup()
        let bridge = AppStackHostBridge(notices: interactor)
        let statuses = ["1", "2", "3"].map { makeStackStatus(generation: $0) }

        await Task.detached {
            for status in statuses {
                bridge.stackChanged(status: status)
            }
        }.value
        await presenter.changes.wait { presenter.statuses.count == 3 }

        #expect(presenter.statuses.map(\.generation) == ["1", "2", "3"])
    }
}
