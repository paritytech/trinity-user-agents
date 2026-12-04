import SubstrateSdk
import TrUAPIHost

/// Writes each status of the stack the core runs to the app's log.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let logger: LoggerProtocol

    init(logger: LoggerProtocol) {
        self.logger = logger
    }

    func stackChanged(status: StackStatus) {
        let lastRefresh = status.lastRefresh.map { "\($0)" } ?? "none yet"
        let mismatches = status.mismatches.map(\.logDescription)
        logger.info(
            "[truapi] stack generation \(status.generation): stale \(status.stale), expired \(status.expired), "
                + "restart required \(status.restartRequired), last refresh \(lastRefresh), "
                + "mismatches \(mismatches)"
        )
    }
}

private extension StackMismatch {
    var logDescription: String {
        switch self {
        case let .genesisHash(role, named, answered):
            "the \(role) chain gave genesis hash \(answered.toHex(includePrefix: true)), "
                + "not \(named.toHex(includePrefix: true))"
        case let .networkSuffix(named, answered):
            "People's NetworkSuffix is \"\(answered)\", not the stack's tld \"\(named)\""
        }
    }
}
