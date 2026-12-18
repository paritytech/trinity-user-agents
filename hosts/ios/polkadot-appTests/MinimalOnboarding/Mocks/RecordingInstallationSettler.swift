@testable import polkadot_app
import Foundation

final class RecordingInstallationSettler: InstallationStatusSettling, @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0

    var settleCount: Int { lock.withLock { count } }

    func settle() async {
        lock.withLock { count += 1 }
    }
}
