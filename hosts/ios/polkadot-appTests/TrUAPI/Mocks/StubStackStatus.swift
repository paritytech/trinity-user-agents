import TrUAPIHost

extension StackStatus {
    /// A status with no fetch yet and no mismatches.
    static func stub(
        generation: String = "1",
        stale: Bool = false,
        expired: Bool = false,
        restartRequired: Bool = false
    ) -> StackStatus {
        StackStatus(
            descriptor: "{}",
            generation: generation,
            stale: stale,
            expired: expired,
            restartRequired: restartRequired,
            lastRefresh: nil,
            mismatches: []
        )
    }
}
