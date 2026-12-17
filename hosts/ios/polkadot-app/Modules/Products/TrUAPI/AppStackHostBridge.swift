import Foundation
import EventCenter
import SubstrateSdk
import TrUAPIHost

/// Passes each status of the stack the core runs to the stack notice presenter, and tells the chain sync when the
/// stack's chain config changes. The core logs each status itself.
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
