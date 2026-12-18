import Foundation
import TrUAPIHost

/// Passes each status of the stack the core runs to the stack notice presenter. The core logs each one itself.
final class AppStackHostBridge: StackHostBridge, @unchecked Sendable {
    private let notices: StackNoticePresenterProtocol

    init(notices: StackNoticePresenterProtocol) {
        self.notices = notices
    }

    func stackChanged(status: StackStatus) {
        // The main queue keeps the order the core reported in, which separate main-actor tasks do not promise.
        DispatchQueue.main.async { [notices] in
            MainActor.assumeIsolated {
                notices.update(to: status)
            }
        }
    }
}
