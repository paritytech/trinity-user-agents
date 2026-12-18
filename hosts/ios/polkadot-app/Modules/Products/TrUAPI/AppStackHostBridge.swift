import Foundation
import EventCenter
import TrUAPIHost

/// Passes each status of the stack the core runs to the stack notice presenter, and tells the chain sync when the
/// stack's chain config changes. The core logs both itself.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let notices: StackNoticePresenterProtocol
    private let eventCenter: EventCenterProtocol

    init(notices: StackNoticePresenterProtocol, eventCenter: EventCenterProtocol) {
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
        eventCenter.notify(with: StackChainConfigChanged())
    }
}
