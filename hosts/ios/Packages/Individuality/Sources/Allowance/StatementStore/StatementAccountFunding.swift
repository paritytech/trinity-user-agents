import Foundation
import SubstrateSdk

public protocol StatementAccountFunding {
    /// Local-only: whether the account's record was allocated or renewed for `period` or later.
    /// It does not read the chain, so a slot another installation replaced on chain is not reflected.
    func hasAllocation(accountId: AccountId, coveringPeriod period: UInt32) async throws -> Bool

    func ensureFunded(
        holder: StatementStoreAllowanceHolder,
        priority: AllowanceRecord.Priority,
        domain: AllowanceRecord.Domain
    ) async throws
}
