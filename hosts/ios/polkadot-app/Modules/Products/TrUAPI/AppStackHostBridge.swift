import Foundation
import TrUAPIHost

/// Passes each status of the stack the core runs to the stack notice interactor. The core logs each one itself.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let notices: StackStatusReceiving

    init(notices: StackStatusReceiving) {
        self.notices = notices
    }

    func stackChanged(status: StackStatus) {
        notices.receive(status: status)
    }
}
