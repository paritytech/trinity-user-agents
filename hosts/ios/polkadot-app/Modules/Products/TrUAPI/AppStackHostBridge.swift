import SubstrateSdk
import TrUAPIHost

/// Writes each status of the stack the core runs to the app's log.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let logger: LoggerProtocol

    init(logger: LoggerProtocol) {
        self.logger = logger
    }

    func stackChanged(status: StackStatus) {
        let lastRefresh = status.lastRefresh.map(String.init(describing:)) ?? "none yet"
        let mismatches = status.mismatches.map(\.description)
        logger.info(
            "[truapi.stack] stack generation \(status.generation): stale \(status.stale), expired \(status.expired), "
                + "restart required \(status.restartRequired), last refresh \(lastRefresh), "
                + "mismatches \(mismatches)"
        )
    }
}
