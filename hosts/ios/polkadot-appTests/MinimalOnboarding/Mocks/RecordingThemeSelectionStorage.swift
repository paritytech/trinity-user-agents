@testable import polkadot_app
import Foundation

final class RecordingThemeSelectionStorage: ThemeSelectionStoring, @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0

    var selectedCount: Int { lock.withLock { count } }
    var hasSelectedTheme: Bool { selectedCount > 0 }

    func setSelected() {
        lock.withLock { count += 1 }
    }
}
