/// The name and number picked on the Minimal screen, which the username claim that follows starts from.
@MainActor
enum MinimalOnboardingDraft {
    static var username: Username?

    static func takeUsername() -> Username? {
        defer { username = nil }
        return username
    }
}
