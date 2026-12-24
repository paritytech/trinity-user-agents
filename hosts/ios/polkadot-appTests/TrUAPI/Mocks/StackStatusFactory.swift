import TrUAPIHost

/// A status with no fetch yet and no mismatches.
func makeStackStatus(
    generation: String = "1",
    stale: Bool = false,
    restartRequired: Bool = false
) -> StackStatus {
    StackStatus(
        descriptor: "{}",
        generation: generation,
        stale: stale,
        expired: false,
        restartRequired: restartRequired,
        lastRefresh: nil,
        mismatches: []
    )
}
