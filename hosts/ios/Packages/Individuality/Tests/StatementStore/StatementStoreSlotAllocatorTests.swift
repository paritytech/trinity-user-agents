import Foundation
import SubstrateSdk
import SubstrateOperation
import StructuredConcurrency
import Testing
@testable import Individuality

struct StatementStoreSlotAllocatorTests {
    private let keyManager = FakeBandersnatchKeyManaging()
    private let chainId = "polkadot"
    private let accountId = Data(repeating: 0x01, count: 32)
    private let period: UInt32 = 100

    @Test func freeSlotIsClaimedWithSetCall() async throws {
        let submitter = FakeSubmitter()
        let originFactory = FakeOriginFactory()
        let allocator = makeAllocator(
            freeSlot: .success(SSSFreeSlotInfo(period: period, seq: 5, personOrigin: .lite(0, keyManager))),
            submitter: submitter,
            originFactory: originFactory
        )

        let outcome = try await allocator.assignSlot(accountId: accountId, priority: .normal)

        #expect(outcome == period)
        let submitted = try #require(
            submitter.submittedCalls.last as? RuntimeCall<ResourcesPallet.SetStatementStoreAccountCall>
        )
        #expect(submitted.args.seq == 5)
        #expect(submitted.args.targetAccount == accountId)
        #expect(submitter.submittedCalls.count == 1)
        #expect(originFactory.sssOriginCalls.map(\.seq) == [5])
    }

    @Test func fullPeriodReplacesNoSlotWhateverThePriority() async throws {
        let submitter = FakeSubmitter()
        let originFactory = FakeOriginFactory()
        let allocator = makeAllocator(freeSlot: .success(nil), submitter: submitter, originFactory: originFactory)

        for priority in [AllowanceRecord.Priority.normal, .high, .critical] {
            await #expect(throws: StatementStoreAllowanceError.noSlotsAvailable) {
                try await allocator.assignSlot(accountId: accountId, priority: priority)
            }
        }
        #expect(submitter.submittedCalls.isEmpty)
        #expect(originFactory.holderOriginCalls.isEmpty)
    }

    @Test func slotReadFailureIsRethrown() async throws {
        let submitter = FakeSubmitter()
        let allocator = makeAllocator(
            freeSlot: .failure(AllowanceSlotAssignmentError.noSlotsAvailable),
            submitter: submitter,
            originFactory: FakeOriginFactory()
        )

        await #expect(throws: AllowanceSlotAssignmentError.self) {
            try await allocator.assignSlot(accountId: accountId, priority: .normal)
        }
        #expect(submitter.submittedCalls.isEmpty)
    }
}

private extension StatementStoreSlotAllocatorTests {
    func makeAllocator(
        freeSlot: Result<SSSFreeSlotInfo?, Error>,
        submitter: FakeSubmitter,
        originFactory: FakeOriginFactory
    ) -> StatementStoreSlotAllocator {
        let slotProvider = FakeSlotInfoProvider()
        slotProvider.updateFreeSlot(freeSlot)

        return StatementStoreSlotAllocator(
            chainId: chainId,
            dependencies: .init(
                originFactory: originFactory,
                submitter: submitter,
                slotInfoProvider: slotProvider
            ),
            serialQueue: SerialOperationQueue()
        )
    }
}
