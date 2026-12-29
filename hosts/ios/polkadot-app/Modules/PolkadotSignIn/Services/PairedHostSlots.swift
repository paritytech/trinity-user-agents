import Foundation
import FoundationExt
import Individuality
import SubstrateSdk
import TrUAPIHost

/// The statement store slot of each paired host. The core asks for one when a
/// host pairs and gives it back when the host is gone.
protocol PairedHostSlotAllocating: Sendable {
    /// Throws `PairedHostSlotError`.
    func allocate(for peer: PairedSsoPeer) async throws
    func release(for peer: PairedSsoPeer) async throws
}

final class PairedHostSlots: @unchecked Sendable {
    private let allowanceManager: any AllowanceManaging<StatementStoreAllowanceHolder> & StatementAccountFunding
    private let dateProvider: DateProviding

    init(
        allowanceManager: any AllowanceManaging<StatementStoreAllowanceHolder> & StatementAccountFunding,
        dateProvider: DateProviding = NowDateProvider()
    ) {
        self.allowanceManager = allowanceManager
        self.dateProvider = dateProvider
    }
}

extension PairedHostSlots: PairedHostSlotAllocating {
    func allocate(for peer: PairedSsoPeer) async throws {
        do {
            // The `.ignore` policy goes by the chain's slot table, which still lists a slot whose
            // record was released, and a slot without a record is not renewed.
            guard try await !isAllocated(peer.statementAccountId) else { return }

            try await allowanceManager.allocate(
                holder: .remote(accountId: peer.statementAccountId),
                policy: .increase,
                priority: .high,
                domain: .device
            )
        } catch AllowanceSlotAssignmentError.noSlotsAvailable,
            StatementStoreAllowanceError.noSlotsAvailable,
            StatementStoreAllowanceError.noEvictableSlots {
            throw PairedHostSlotError.NoFreeSlot
        } catch {
            throw PairedHostSlotError.Failed(reason: "\(error)")
        }
    }

    func release(for peer: PairedSsoPeer) async throws {
        try await allowanceManager.release(with: .accountIds([peer.statementAccountId]))
    }
}

private extension PairedHostSlots {
    func isAllocated(_ accountId: AccountId) async throws -> Bool {
        let period = await UInt32(dateProvider.read().timeIntervalSince1970 / .secondsInDay)

        return try await allowanceManager.hasAllocation(accountId: accountId, coveringPeriod: period)
    }
}
