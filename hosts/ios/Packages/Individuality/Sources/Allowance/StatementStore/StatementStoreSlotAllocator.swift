import Foundation
import SubstrateSdk
import KeyDerivation
import ChainStore
import ExtrinsicService
import StructuredConcurrency

public final class StatementStoreSlotAllocator: AllowanceSlotAllocating {
    public struct Dependencies {
        let originFactory: AsResourcesOriginCreating
        let submitter: SlotAssignmentSubmitting
        let slotInfoProvider: StatementStoreSlotInfoProviding

        public init(
            originFactory: AsResourcesOriginCreating,
            submitter: SlotAssignmentSubmitting,
            slotInfoProvider: StatementStoreSlotInfoProviding
        ) {
            self.originFactory = originFactory
            self.submitter = submitter
            self.slotInfoProvider = slotInfoProvider
        }
    }

    private let chainId: ChainId
    private let dependencies: Dependencies
    private let serialQueue: SerialOperationQueue

    public init(chainId: ChainId, dependencies: Dependencies, serialQueue: SerialOperationQueue) {
        self.chainId = chainId
        self.dependencies = dependencies
        self.serialQueue = serialQueue
    }

    /// Claims a free slot. A taken slot is never replaced: a slot is keyed on chain by the person's alias for
    /// (period, seq), so handing it to another account would show that both accounts belong to one person.
    public func assignSlot(accountId: AccountId, priority _: AllowanceRecord.Priority) async throws -> UInt32 {
        try await markStallRegion("Reserving SS slot") {
            try await serialQueue.run { [weak self] in
                guard let self else { throw AllowanceSlotAssignmentError.noSlotsAvailable }

                let freeSlot = try await markStallRegion("Reading chain state") {
                    try await self.dependencies.slotInfoProvider.freeSlot()
                }

                guard let freeSlot else {
                    throw StatementStoreAllowanceError.noSlotsAvailable
                }

                try await claimFreeSlot(freeSlot, accountId: accountId)
                return freeSlot.period
            }
        }
    }
}

private extension StatementStoreSlotAllocator {
    func claimFreeSlot(_ slot: SSSFreeSlotInfo, accountId: AccountId) async throws {
        try await submitSetCall(
            period: slot.period,
            seq: slot.seq,
            personOrigin: slot.personOrigin,
            targetAccount: accountId
        )
    }

    func submitSetCall(period: UInt32, seq: UInt32, personOrigin: PersonOrigin, targetAccount: AccountId) async throws {
        let callData = ResourcesPallet.SetStatementStoreAccountCall(
            period: period,
            seq: seq,
            targetAccount: targetAccount
        )()

        try await markStallRegion("Submitting") {
            try await dependencies.submitter.submit(
                call: callData,
                makeOrigin: { [originFactory = dependencies.originFactory] chain in
                    try await originFactory.createSSSOrigin(
                        personOrigin: personOrigin,
                        period: period,
                        seq: seq,
                        chain: chain
                    )
                },
                chainId: chainId
            )
        }
    }
}
