import Foundation
import EventCenter
import TrUAPIHost

/// Passes each status of the stack the core runs to the stack notice interactor, and tells the chain sync when the
/// stack's chain config changes. The core logs both itself.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let notices: StackStatusReceiving
    private let eventCenter: EventCenterProtocol

    init(notices: StackStatusReceiving, eventCenter: EventCenterProtocol) {
        self.notices = notices
        self.eventCenter = eventCenter
    }

    func stackChanged(status: StackStatus) {
        notices.receive(status: status)
    }

    func chainConfigChanged() {
        eventCenter.notify(with: StackChainConfigChanged())
    }
}
