import Foundation
import SubstrateSdk
import TrUAPIHost

/// Writes each status of the stack the core runs to the app's log, and shows the user what it needs them to know.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let logger: LoggerProtocol
    private let notices: StackNoticePresenting

    init(logger: LoggerProtocol, notices: StackNoticePresenting) {
        self.logger = logger
        self.notices = notices
    }

    func stackChanged(status: StackStatus) {
        let lastRefresh = status.lastRefresh.map(String.init(describing:)) ?? "none yet"
        let mismatches = status.mismatches.map(\.description)
        logger.info(
            "[truapi] stack generation \(status.generation): stale \(status.stale), expired \(status.expired), "
                + "restart required \(status.restartRequired), last refresh \(lastRefresh), "
                + "mismatches \(mismatches)"
        )

        let states = status.notices()
        // The main queue keeps the order the core reported in, which separate main-actor tasks do not promise.
        DispatchQueue.main.async { [notices] in
            MainActor.assumeIsolated {
                notices.update(to: states)
            }
        }
    }
}
