import struct TrUAPIHost.ProductId
import AsyncExtensions
import BigInt
import Coinage
import Foundation
import Products
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import SubstrateSdk
import Testing
@testable import polkadot_app

@Suite(.timeLimit(.minutes(1)))
struct ProductPaymentsTests {
    /// A throttled coinage must not change coin rows, and accepting a top-up writes them. Its
    /// denomination context comes back with the next setup.
    @Test
    func aTopUpMadeWhileCoinageIsThrottledWaitsForTheSetup() async throws {
        let incoming = RecordingIncomingPaymentService()
        let coinage = ThrottledCoinageService(incomingPaymentService: incoming)
        let payments = makePayments(coinage)

        let topUp = Task {
            try await payments.acceptTopUp(
                productId: ProductId("example.dot"),
                id: Data(repeating: 1, count: 32),
                amount: 10,
                source: .privateKey(Data(repeating: 2, count: 64))
            )
        }
        try await withTimeout(.hangGuard) { await coinage.waitForContextRequest() }
        #expect(incoming.accepted.isEmpty)

        await coinage.setUp()
        try await withTimeout(.hangGuard) { try await topUp.value }

        #expect(incoming.accepted == [10])
    }

    /// Otherwise the user is asked to approve a payment that then hangs until coinage is set up again.
    @Test
    func aBalanceCheckMadeWhileCoinageIsThrottledWaitsForTheSetup() async throws {
        let coinage = ThrottledCoinageService(incomingPaymentService: RecordingIncomingPaymentService())
        let payments = makePayments(coinage)

        let check = Task { try await payments.canSpend(10) }
        try await withTimeout(.hangGuard) { await coinage.waitForContextRequest() }
        #expect(await coinage.balanceAsks == 0)

        await coinage.setUp()

        #expect(try await withTimeout(.hangGuard) { try await check.value })
    }
}

private extension ProductPaymentsTests {
    func makePayments(_ coinage: ThrottledCoinageService) -> ProductPayments {
        ProductPayments(
            support: PaymentsSupport(coinageService: coinage),
            approvalRequester: UnusedApprovalRequester(),
            privacyConfirmer: UnusedPrivacyConfirmer(),
            recyclingStrategy: CoinageRecyclingStrategyStore.shared
        )
    }
}
