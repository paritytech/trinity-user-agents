import Foundation
import SubstrateSdk
import TrUAPIHost

/// Writes each status of the stack the core runs to the app's log, and shows the user what it needs them to know.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let logger: LoggerProtocol
    private let services: StackServicesProviding
    private let notices: StackNoticePresenter

    init(logger: LoggerProtocol, services: StackServicesProviding, notices: StackNoticePresenter) {
        self.logger = logger
        self.services = services
        self.notices = notices
    }

    /// The core's notice, or a restart once the core runs a copy whose services the app does not, unless the stack
    /// has shut down.
    static func notice(_ coreNotice: StackNotice?, appRunsTheCoresServices: Bool) -> StackNotice? {
        guard !appRunsTheCoresServices, coreNotice != .expired else {
            return coreNotice
        }
        return .restartRequired
    }

    func stackChanged(status: StackStatus) {
        let lastRefresh = status.lastRefresh.map { "\($0)" } ?? "none yet"
        let mismatches = status.mismatches.map(\.logDescription)
        let appRunsTheCoresServices = services.runs(status.services())
        logger.info(
            "[truapi] stack generation \(status.generation): stale \(status.stale), expired \(status.expired), "
                + "restart required \(status.restartRequired), last refresh \(lastRefresh), "
                + "mismatches \(mismatches), app runs its services \(appRunsTheCoresServices)"
        )

        let notice = Self.notice(status.notice(), appRunsTheCoresServices: appRunsTheCoresServices)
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
