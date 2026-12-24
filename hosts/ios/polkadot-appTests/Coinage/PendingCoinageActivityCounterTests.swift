import Coinage
import DurableTransactions
import Foundation
import Testing
@testable import polkadot_app

/// Settled rows and rows of another domain must not hold a transfer back.
@Suite("Pending coinage activity counter")
struct PendingCoinageActivityCounterTests {
    @Test("counts unsettled transfers and live ledger rows; settled ones are left out")
    func countsPendingActivity() async throws {
        let world = TransferStateTestWorld()
        try await world.setup()
        let counter = PendingCoinageActivityCounter(storageFacade: world.facade)

        try await seedTransfers(in: world)
        try await seedLedgerRows(in: CoinageCoreDataLedger(storageFacade: world.facade))

        let activity = try await counter.countPendingActivity()

        #expect(activity == PendingCoinageActivity(receiving: 3, txOperations: 3))
    }

    @Test("an empty store has nothing pending")
    func emptyStoreIsEmpty() async throws {
        let world = TransferStateTestWorld()
        try await world.setup()

        let activity = try await PendingCoinageActivityCounter(storageFacade: world.facade).countPendingActivity()

        #expect(activity.isEmpty)
    }
}

private extension PendingCoinageActivityCounterTests {
    /// Outgoing sends are left out on purpose: their ledger rows are counted as txOperations.
    func seedTransfers(in world: TransferStateTestWorld) async throws {
        _ = try await world.saveTransfer(.outgoing)
        _ = try await world.saveTransfer(.incoming)
        let claiming = try await world.saveTransfer(.incoming)
        let claimedIn = try await world.saveTransfer(.incoming)
        let claimedInFinal = try await world.saveTransfer(.incoming)
        let failedIn = try await world.saveTransfer(.incoming)

        try await world.store.updateIncoming(messageId: claiming.messageId, state: .init(status: .claiming))
        try await world.store.updateIncoming(messageId: claimedIn.messageId, state: .init(status: .claimed))
        try await world.store.updateIncoming(
            messageId: claimedInFinal.messageId,
            state: .init(status: .claimedFinalized)
        )
        try await world.store.updateIncoming(messageId: failedIn.messageId, state: .init(status: .failed))
    }

    func seedLedgerRows(in ledger: CoinageCoreDataLedger) async throws {
        let coinageIds = try await ledger.durable.register(
            (1 ... 4).map { registration(domain: .coinage, seed: UInt8($0)) }
        ) { _, _ in }
        try await ledger.updateStatus(coinageIds[1], to: .pendingSuccess)
        try await ledger.updateStatus(coinageIds[2], to: .finalizedSuccess)
        try await ledger.updateStatus(coinageIds[3], to: .failure)

        _ = try await ledger.durable.schedule(
            [DurableTxSchedule(
                domainId: .coinage,
                groupId: nil,
                policy: SubmissionPolicy(id: SubmissionPolicyId("test-policy"), params: Data([1]))
            )],
            in: nil
        ) { _, _ in }

        _ = try await ledger.durable.register([registration(domain: .coinageInstallation, seed: 9)]) { _, _ in }
    }

    func registration(domain: TxDomainId, seed: UInt8) -> DurableTxRegistration {
        DurableTxRegistration(
            domainId: domain,
            groupId: nil,
            txHash: Data(repeating: seed, count: 32),
            checkpoint: BlockRef(number: 100, hash: Data([100])),
            mortalityBlocks: 64
        )
    }
}
