import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct AppStackHostBridgeTests {
    /// The core reports each status from its own thread, and the user has to end up with the notice of the last
    /// one, so the presenter gets the notice of each status in the order the core reported them. The core picks
    /// each for the bridge's audience, so a user sees a stale copy behind a stack that has shut down.
    @Test
    func theNoticesReachThePresenterInTheOrderTheCoreReportedThem() async {
        let presenter = RecordingNoticePresenter()
        let bridge = AppStackHostBridge(logger: StubLogger(), notices: presenter, audience: .users)
        let statuses = [status(stale: true, expired: true), status(restartRequired: true), status()]

        await Task.detached {
            for status in statuses {
                bridge.stackChanged(status: status)
            }
        }.value
        await mainQueueRan()

        #expect(presenter.notices == [.stale, .restartRequired, nil])
    }
}

private func status(stale: Bool = false, expired: Bool = false, restartRequired: Bool = false) -> StackStatus {
    StackStatus(
        descriptor: "{}",
        generation: "1",
        stale: stale,
        expired: expired,
        restartRequired: restartRequired,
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
    private(set) var notices: [StackNotice?] = []

    func update(to notice: StackNotice?) {
        notices.append(notice)
    }
}
