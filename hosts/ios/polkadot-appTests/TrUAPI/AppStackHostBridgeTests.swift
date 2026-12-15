import Foundation
import EventCenter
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
        let bridge = AppStackHostBridge(logger: StubLogger(), notices: presenter, eventCenter: MockEventCenter())
        let statuses = ["1", "2", "3"].map { makeStackStatus(generation: $0) }

        await Task.detached {
            for status in statuses {
                bridge.stackChanged(status: status)
            }
        }.value
        await mainQueueRan()

        #expect(presenter.statuses.map(\.generation) == ["1", "2", "3"])
    }

    /// The chain sync takes the chain config again only when it hears of the change, or the wallet keeps the payment
    /// asset Remote Config lists until the next launch.
    @Test
    func aChangedChainConfigReachesTheChainSync() {
        let eventCenter = MockEventCenter()
        let syncs = ChainConfigChanges()
        eventCenter.add(observer: syncs, dispatchIn: nil)
        let bridge = AppStackHostBridge(
            logger: StubLogger(),
            notices: RecordingNoticePresenter(),
            eventCenter: eventCenter
        )

        bridge.chainConfigChanged()

        #expect(syncs.count == 1)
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

private final class ChainConfigChanges: AppEventVisiting {
    private(set) var count = 0

    func processStackChainConfigChanged(event _: StackChainConfigChanged) {
        count += 1
    }
}
