import Foundation

public extension NetworksSummary {
    /// The networks in trouble, worst first, or nil when all are fine.
    var accessibilityValue: String? {
        let phrases = networksWorstFirst
            .filter { $0.condition != .fine }
            .map { "\($0.title), \($0.condition.title)" }

        guard !phrases.isEmpty else {
            return nil
        }

        return phrases.formatted(.list(type: .and))
    }
}
