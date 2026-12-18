import Foundation
import os

/// Decides whether a failed apply is retried by reconnecting or ends the transfer.
protocol DeviceTransferRetryUpdateStrategyProtocol: Sendable {
    /// Records a failed apply while the receiver's checkpoint is `checkpoint` and returns whether to retry.
    func shouldRetry(failedUpdateAt checkpoint: UInt64) -> Bool
}

/// Bounds failures per checkpoint for one run. Keyed by checkpoint rather than update id because a resend after a
/// reconnect carries a new id; a run that keeps failing without moving its checkpoint is stuck.
final class DeviceTransferRetryUpdateStrategy: DeviceTransferRetryUpdateStrategyProtocol {
    private let limit: Int
    private let failures = OSAllocatedUnfairLock<[UInt64: Int]>(initialState: [:])

    init(limit: Int = 3) {
        self.limit = limit
    }

    func shouldRetry(failedUpdateAt checkpoint: UInt64) -> Bool {
        failures.withLock { failures in
            failures[checkpoint, default: 0] += 1
            return failures[checkpoint, default: 0] < limit
        }
    }
}
