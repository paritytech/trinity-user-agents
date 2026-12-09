import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct AppStackHostBridgeTests {
    /// The core reports each status from its own thread, and the user has to end up with the notice of the last
    /// one, so the presenter gets the states of each status in the order the core reported them. It gets every
    /// state of a status, since a release build that hides the first still shows the next.
    @Test
    func theNoticesReachThePresenterInTheOrderTheCoreReportedThem() async {
        let presenter = RecordingNoticePresenter()
        let bridge = AppStackHostBridge(logger: StubLogger(), notices: presenter)
        let statuses = [status(stale: true, expired: true), status(stale: true), status()]

        await Task.detached {
            for status in statuses {
                bridge.stackChanged(status: status)
            }
        }.value
        await mainQueueRan()

        #expect(presenter.notices == [[.expired, .stale], [.stale], []])
    }
}

private func status(stale: Bool = false, expired: Bool = false) -> StackStatus {
    StackStatus(
        descriptor: "{}",
        generation: "1",
        stale: stale,
        expired: expired,
        restartRequired: false,
        lastRefresh: nil,
        mismatches: []
    )
}

/// Returns once the main queue has run the blocks submitted to it before this call.
private func mainQueueRan() async {
    await withCheckedContinuation { continuation in
        DispatchQueue.main.async {
            continuation.resume()
        }
    }
}

@MainActor
private final class RecordingNoticePresenter: StackNoticePresenting {
    private(set) var notices: [[StackNotice]] = []

    func update(to notices: [StackNotice]) {
        self.notices.append(notices)
    }
}
