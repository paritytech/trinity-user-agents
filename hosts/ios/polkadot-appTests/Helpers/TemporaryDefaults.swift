import Foundation
import Testing

/// Runs `body` on a fresh defaults suite, removed again when it returns.
func withTemporaryDefaults(_ body: (UserDefaults) async throws -> Void) async throws {
    let suiteName = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }
    try await body(defaults)
}
