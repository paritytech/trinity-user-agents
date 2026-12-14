import Foundation
import Individuality
import StructuredConcurrency
import Testing
@testable import Coinage

/// Drives the real service from a tracked-voucher snapshot through both subscription phases to the
/// location writes, with only the chain reads stubbed.
@Suite("VoucherLocationService pipeline", .timeLimit(.minutes(5)))
struct VoucherLocationPipelineTests {
    private let exponent: Int16 = 5
    private let ring = RecyclerKey(exponent: 5, index: 9)
    private let database = StubDatabaseDependencyFactory()
    private let chain = StubVoucherLocationChainReader()

    @Test(
        "Only a voucher no local entry spends or has spent gets an alias request",
        arguments: [CoinageTxStatus.pending, .finalizedSuccess]
    )
    func aliasRequestsSkipVouchersOfLocalEntries(_ consumerStatus: CoinageTxStatus) async throws {
        // Given
        database.trackedVouchers.value = [tracked(1), tracked(2, consumerStatus: consumerStatus)]
        let service = makeService()
        service.setup()
        defer { service.throttle() }

        // When
        let members = try await next { await chain.nextSubscription() }
        members.send(MemberStatusResult(ringPositionUpdates: [included(1, position: 0), included(2, position: 1)]))
        let rings = try await next { await chain.nextSubscription() }

        // Then
        #expect(members.mappingKeys == [memberKey(1), memberKey(2)])
        #expect(rings.mappingKeys == [
            SubscriptionKey.ringStatus(recycler: ring).mappingKey,
            SubscriptionKey.unloadedCount(recycler: ring).mappingKey,
            SubscriptionKey.alias(index: 1).mappingKey
        ])
    }

    @Test("An unloaded alias writes the voucher unloaded, and its retraction writes the ring back")
    func unloadedAliasIsWrittenAndRetractionRestoresRing() async throws {
        // Given
        database.trackedVouchers.value = [tracked(1), tracked(2)]
        let service = makeService()
        service.setup()
        defer { service.throttle() }

        let members = try await next { await chain.nextSubscription() }
        members.send(MemberStatusResult(ringPositionUpdates: [included(1, position: 0), included(2, position: 1)]))
        let rings = try await next { await chain.nextSubscription() }

        // When
        rings.send(MemberStatusResult(
            ringStatusUpdates: [.init(recycler: ring, ringKeysStatus: .init(total: 10, included: 2))],
            aliasUpdates: [.init(index: 1, aliasState: .unloaded)]
        ))
        let spent = try await next { await database.voucherLocationRepository.nextSave() }

        rings.send(MemberStatusResult(aliasUpdates: [.init(index: 1, aliasState: nil)]))
        let restored = try await next { await database.voucherLocationRepository.nextSave() }

        // Then
        #expect(state(of: 1, in: spent) == .unloaded)
        #expect(state(of: 2, in: spent)?.recycler?.index == ring.index)
        #expect(state(of: 2, in: spent)?.recycler?.membersCount == 2)

        #expect(state(of: 1, in: restored)?.recycler?.index == ring.index)
        #expect(state(of: 1, in: restored)?.recycler?.membersCount == 2)
    }
}

// MARK: - Helpers

private extension VoucherLocationPipelineTests {
    func makeService() -> VoucherLocationService {
        VoucherLocationService(
            instanceId: 0,
            databaseFactory: database,
            chainReader: chain,
            ringCapacityProvider: StubRingCapacityProvider(capacities: [exponent: 10]),
            voucherKeyFactory: VoucherKeypairFactory(
                entropyManager: MockEntropyManager(entropy: Data(repeating: 0x5A, count: 32))
            ),
            logger: StubLogger()
        )
    }

    func tracked(_ index: CoinageKeyIndex, consumerStatus: CoinageTxStatus? = nil) -> TrackedVoucher {
        TrackedVoucher(
            voucher: Voucher(
                exponent: exponent,
                derivationIndex: index,
                allocatedAt: Date(timeIntervalSinceReferenceDate: 0),
                readyAt: Date(timeIntervalSinceReferenceDate: 60),
                remoteState: .onboarding,
                publicKey: publicKey(index)
            ),
            state: CoinageAssetState(handedOff: false, consumerStatus: consumerStatus, minterStatus: .finalizedSuccess)
        )
    }

    func publicKey(_ index: CoinageKeyIndex) -> PublicKey {
        Data(repeating: UInt8(truncatingIfNeeded: index.item + 0x40), count: 32)
    }

    func memberKey(_ index: CoinageKeyIndex) -> String {
        SubscriptionKey.member(publicKey: publicKey(index)).mappingKey
    }

    func included(_ index: CoinageKeyIndex, position: UInt32) -> MemberStatusResult.MemberUpdate {
        .init(
            publicKey: publicKey(index),
            ringPosition: .included(.init(ringIndex: ring.index, ringPage: 0, ringPosition: position))
        )
    }

    func state(of index: CoinageKeyIndex, in updates: [VoucherLocationUpdate]) -> Voucher.OnChainState? {
        updates.first { $0.derivationIndex == index }?.remoteState
    }

    /// The timeout is a hang guard only; a healthy run is driven entirely by the sends above.
    func next<T: Sendable>(_ operation: @Sendable @escaping () async -> T?) async throws -> T {
        try #require(try await withTimeout(.seconds(60)) { await operation() })
    }
}
