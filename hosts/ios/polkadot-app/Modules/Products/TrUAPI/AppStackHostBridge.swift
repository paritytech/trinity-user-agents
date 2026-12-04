import Foundation
import SubstrateSdk
import TrUAPIHost

/// Writes each status of the stack the core runs to the app's log, and shows the user what it needs them to know.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let logger: LoggerProtocol
    private let notices: StackNoticePresenter

    init(logger: LoggerProtocol, notices: StackNoticePresenter) {
        self.logger = logger
        self.notices = notices
    }

    func stackChanged(status: StackStatus) {
        let lastRefresh = status.lastRefresh.map { "\($0)" } ?? "none yet"
        let mismatches = status.mismatches.map(\.logDescription)
        logger.info(
            "[truapi] stack generation \(status.generation): stale \(status.stale), expired \(status.expired), "
                + "restart required \(status.restartRequired), last refresh \(lastRefresh), "
                + "mismatches \(mismatches)"
        )

        let notice = status.notice()
        // The main queue keeps the order the core reported in, which separate main-actor tasks do not promise.
        DispatchQueue.main.async { [notices] in
            MainActor.assumeIsolated {
                notices.update(to: notice)
            }
        }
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
