import Foundation
import SubstrateSdk
import TrUAPIHost

/// Writes each status of the stack the core runs to the app's log, and shows the notice the core picks from it for
/// `audience`, or a restart once the core runs services the app does not.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let logger: LoggerProtocol
    private let services: StackServicesProviding
    private let notices: StackNoticePresenting
    private let audience: StackNoticeAudience

    init(
        logger: LoggerProtocol,
        services: StackServicesProviding,
        notices: StackNoticePresenting,
        audience: StackNoticeAudience
    ) {
        self.logger = logger
        self.services = services
        self.notices = notices
        self.audience = audience
    }

    /// The core's notice, or a restart once the core runs a copy whose services the app does not. Only a stack that
    /// has shut down outranks the restart, for an audience the core shows that to.
    static func notice(_ coreNotice: StackNotice?, appRunsTheCoresServices: Bool) -> StackNotice? {
        guard !appRunsTheCoresServices, coreNotice != .expired else {
            return coreNotice
        }
        return .restartRequired
    }

    func stackChanged(status: StackStatus) {
        let lastRefresh = status.lastRefresh.map(String.init(describing:)) ?? "none yet"
        let mismatches = status.mismatches.map(\.description)
        let appRunsTheCoresServices = services.runs(status.services())
        logger.info(
            "[truapi] stack generation \(status.generation): stale \(status.stale), expired \(status.expired), "
                + "restart required \(status.restartRequired), last refresh \(lastRefresh), "
                + "mismatches \(mismatches), app runs its services \(appRunsTheCoresServices)"
        )

        let notice = Self.notice(status.notice(audience: audience), appRunsTheCoresServices: appRunsTheCoresServices)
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
