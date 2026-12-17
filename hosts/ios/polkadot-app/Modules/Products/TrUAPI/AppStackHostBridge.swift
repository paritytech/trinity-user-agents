import Foundation
import EventCenter
import SubstrateSdk
import TrUAPIHost

/// Writes each status of the stack the core runs to the app's log and passes it to the stack notice presenter, and
/// tells the chain sync when the stack's chain config changes.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let logger: LoggerProtocol
    private let notices: StackNoticePresenting
    private let eventCenter: EventCenterProtocol

    init(logger: LoggerProtocol, notices: StackNoticePresenting, eventCenter: EventCenterProtocol) {
        self.logger = logger
        self.notices = notices
        self.eventCenter = eventCenter
    }

    func stackChanged(status: StackStatus) {
        let lastRefresh = status.lastRefresh.map(String.init(describing:)) ?? "none yet"
        let mismatches = status.mismatches.map(\.description)
        logger.info(
            "[truapi.stack] stack generation \(status.generation): stale \(status.stale), expired \(status.expired), "
                + "restart required \(status.restartRequired), last refresh \(lastRefresh), "
                + "mismatches \(mismatches)"
        )

        // The main queue keeps the order the core reported in, which separate main-actor tasks do not promise.
        DispatchQueue.main.async { [notices] in
            MainActor.assumeIsolated {
                notices.update(to: status)
            }
        }
    }

    func chainConfigChanged() {
        logger.info("[truapi] the stack's chain config changed")
        eventCenter.notify(with: StackChainConfigChanged())
    }
}
