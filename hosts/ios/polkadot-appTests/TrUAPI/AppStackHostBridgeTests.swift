import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct AppStackHostBridgeTests {
    /// The core reports each status from its own thread, and the user has to end up with the notice of the last
    /// one, so the presenter gets each status in the order the core reported them.
    @Test
    func theStatusesReachThePresenterInTheOrderTheCoreReportedThem() async {
        let presenter = RecordingNoticePresenter()
        let bridge = AppStackHostBridge(logger: StubLogger(), notices: presenter)
        let statuses = ["1", "2", "3"].map { StackStatus.stub(generation: $0) }

        await Task.detached {
            for status in statuses {
                bridge.stackChanged(status: status)
            }
        }.value
        await mainQueueRan()

        #expect(presenter.statuses.map(\.generation) == ["1", "2", "3"])
    }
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
    private(set) var statuses: [StackStatus] = []

    func update(to status: StackStatus) {
        statuses.append(status)
    }
}
