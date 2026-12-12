import BigInt
import Coinage
import Foundation
import Operation_iOS
import Testing

@testable import polkadot_app

extension CoreDataMapperTests {
    @Suite("VoucherMapper")
    struct VoucherMapperTests {
        private let facade = UserDataStorageTestFacade()
        private var repo: AnyDataProviderRepository<Voucher> { facade.makeRepo(mapper: VoucherMapper()) }

        private func makeVoucher(
            derivationIndex: CoinageKeyIndex = 50,
            remoteState: Voucher.OnChainState = .unlocated
        ) -> Voucher {
            let now = Date(timeIntervalSinceReferenceDate: 1_000_000)
            return Voucher(
                exponent: 10,
                derivationIndex: derivationIndex,
                allocatedAt: now,
                readyAt: now.addingTimeInterval(3_600),
                remoteState: remoteState,
                publicKey: Data(repeating: UInt8(truncatingIfNeeded: derivationIndex.item), count: 32)
            )
        }

        @Test(
            "remoteState round-trips",
            arguments: [
                Voucher.OnChainState.unlocated,
                .onboarding,
                .inRecycler(.init(index: 7, membersCount: 0)),
                .unloaded
            ]
        )
        func roundTripRemoteState(_ remoteState: Voucher.OnChainState) async throws {
            let original = makeVoucher(remoteState: remoteState)
            try await repo.saveOperation({ [original] }, { [] }).asyncExecute()

            let result = try #require(
                try await repo.fetchOperation(by: { original.identifier }, options: .init()).asyncExecute()
            )
            #expect(result == original)
        }

        // MARK: - recyclerFungibility

        @Test("both fungibility fields round-trip", arguments: [UInt8.min, 37, CoinageConstants.fullFungibility])
        func fungibilityRoundTrips(value: UInt8) async throws {
            let now = Date(timeIntervalSinceReferenceDate: 1_000_000)
            let original = Voucher(
                exponent: 10,
                derivationIndex: CoinageKeyIndex(installation: .test, item: 700 + UInt64(value)),
                allocatedAt: now,
                readyAt: now.addingTimeInterval(3_600),
                recyclerFungibility: value,
                maxRecyclerFungibility: CoinageConstants.fullFungibility,
                publicKey: Data(repeating: 0x21, count: 32)
            )
            try await repo.saveOperation({ [original] }, { [] }).asyncExecute()

            let result = try #require(
                try await repo.fetchOperation(by: { original.identifier }, options: .init()).asyncExecute()
            )
            #expect(result.recyclerFungibility == value)
            #expect(result.maxRecyclerFungibility == CoinageConstants.fullFungibility)
        }

        @Test("out-of-range fungibility is clamped on read rather than trapping")
        func fungibilityClamped() async throws {
            let now = Date(timeIntervalSinceReferenceDate: 1_000_000)
            let original = Voucher(
                exponent: 10,
                derivationIndex: 800,
                allocatedAt: now,
                readyAt: now.addingTimeInterval(3_600),
                recyclerFungibility: 250,
                maxRecyclerFungibility: 250,
                publicKey: Data(repeating: 0x22, count: 32)
            )
            try await repo.saveOperation({ [original] }, { [] }).asyncExecute()

            let result = try #require(
                try await repo.fetchOperation(by: { original.identifier }, options: .init()).asyncExecute()
            )
            #expect(result.recyclerFungibility == CoinageConstants.fullFungibility)
        }
    }
}
