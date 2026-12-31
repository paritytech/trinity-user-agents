import Foundation
import Testing

/// A fresh defaults suite, removed again with this object. A test suite keeps it in a stored property.
final class TemporaryDefaults {
    let defaults: UserDefaults
    private let suiteName = UUID().uuidString

    init() throws {
        defaults = try #require(UserDefaults(suiteName: suiteName))
    }

    deinit {
        defaults.removePersistentDomain(forName: suiteName)
    }
}
