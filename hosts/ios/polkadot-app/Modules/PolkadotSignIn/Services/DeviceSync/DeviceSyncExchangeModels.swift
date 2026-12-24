import Foundation

typealias DeviceSyncSleep = @Sendable (Duration) async throws -> Void

let liveDeviceSyncSleep: DeviceSyncSleep = { duration in
    try await Task.sleep(for: duration)
}

enum DeviceSyncConnectionFailure: Error {
    case connectionFailed(Error)
    case disconnected
    case collectionFailed(Error)
    case sendFailed(Error)
    /// An entity could not be applied; the update was not acknowledged and is resent after the session is replaced.
    case applyFailed(Error)
}
