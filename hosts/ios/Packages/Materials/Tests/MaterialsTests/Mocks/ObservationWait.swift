import Observation
import StructuredConcurrency
import StructuredConcurrencyTestSupport

/// Returns once `holds` is true. Observation is armed before each check, so a change between two checks wakes the
/// wait rather than being missed.
@MainActor
func awaitUntil(_ holds: @escaping @Sendable @MainActor () -> Bool) async throws {
    try await withTimeout(.hangGuard) { @MainActor in
        let (changes, signal) = AsyncStream.makeStream(of: Void.self)
        while true {
            try Task.checkCancellation()
            if withObservationTracking(holds, onChange: { signal.yield() }) { return }
            for await _ in changes {
                break
            }
        }
    }
}
