import Foundation
import SubstrateSdk
import TrUAPIHost

/// Writes each status of the stack the core runs to the app's log, and shows the notice the core picks from it for
/// `audience`.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let logger: LoggerProtocol
    private let notices: StackNoticePresenting
    private let audience: StackNoticeAudience

    init(logger: LoggerProtocol, notices: StackNoticePresenting, audience: StackNoticeAudience) {
        self.logger = logger
        self.notices = notices
        self.audience = audience
    }

    func stackChanged(status: StackStatus) {
        let lastRefresh = status.lastRefresh.map(String.init(describing:)) ?? "none yet"
        let mismatches = status.mismatches.map(\.description)
        logger.info(
            "[truapi] stack generation \(status.generation): stale \(status.stale), expired \(status.expired), "
                + "restart required \(status.restartRequired), last refresh \(lastRefresh), "
                + "mismatches \(mismatches)"
        )

        let notice = status.notice(audience: audience)
        // The main queue keeps the order the core reported in, which separate main-actor tasks do not promise.
        DispatchQueue.main.async { [notices] in
            MainActor.assumeIsolated {
                notices.update(to: notice)
            }
        }
    }
}

extension StackNoticeAudience {
    /// Testnet builds are run by testers, release builds by users.
    static var ofThisBuild: StackNoticeAudience {
        #if TESTNET_FEATURE
            .testers
        #else
            .users
        #endif
    }
}
