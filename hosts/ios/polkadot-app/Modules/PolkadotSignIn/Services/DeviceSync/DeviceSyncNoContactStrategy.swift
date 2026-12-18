import Foundation
import SubstrateSdk
import os

/// Decides what happens when the chain returns nothing for a synced contact.
protocol DeviceSyncNoContactStrategyProtocol: Sendable {
    /// Records the miss and returns whether the update should fail so the sender resends it; `false` skips the contact.
    func shouldRetry(missing accountId: AccountId) -> Bool
    /// A contact that resolved starts over on its next miss.
    func didResolve(_ accountId: AccountId)
}

/// One retry per contact: a nil can be a transient node view, a second nil means the contact is gone. Lives above the
/// connection (a sync service, a transfer run) so the resend's miss is the one that skips.
final class DeviceSyncRetryOnceNoContactStrategy: DeviceSyncNoContactStrategyProtocol {
    private let missed = OSAllocatedUnfairLock<Set<AccountId>>(initialState: [])

    func shouldRetry(missing accountId: AccountId) -> Bool {
        missed.withLock { $0.insert(accountId).inserted }
    }

    func didResolve(_ accountId: AccountId) {
        missed.withLock { _ = $0.remove(accountId) }
    }
}
