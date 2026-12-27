import struct TrUAPIHost.ProductId
import AsyncExtensions
import Coinage
import Foundation
import Products
import SubstrateSdk
@testable import polkadot_app

/// Payments that records every ask in order and streams what the test pushes.
final class MockProductPayments: ProductPaymentServing, @unchecked Sendable {
    enum Call: Equatable {
        case checkBalance
        case consent
        case payment(PaymentRequestId)
        case topUp(PaymentTopUpId)
        case followPayment(PaymentRequestId)
        case followTopUp(PaymentTopUpId)
        case followBalance
    }

    let balances = AsyncThrowingStream<CoinageBalance, Error>.makeStream()
    let payments = AsyncThrowingStream<ExternalPaymentStatus, Error>.makeStream()
    let topUps = AsyncThrowingStream<IncomingPaymentStatus, Error>.makeStream()

    private let hasBalance: Bool
    private let lock = NSLock()
    private var recorded: [Call] = []

    init(hasBalance: Bool = true) {
        self.hasBalance = hasBalance
    }

    var calls: [Call] {
        lock.withLock { recorded }
    }

    func balanceStream() async throws -> AnyAsyncSequence<CoinageBalance> {
        record(.followBalance)
        return balances.stream.eraseToAnyAsyncSequence()
    }

    func canSpend(_: Balance) async throws -> Bool {
        record(.checkBalance)
        return hasBalance
    }

    func awaitUserConsent(productId _: ProductId, amount _: Balance, destination _: AccountId) async throws -> Bool {
        record(.consent)
        return true
    }

    func initiatePayment(
        productId _: ProductId,
        id: PaymentRequestId,
        amount _: Balance,
        destination _: AccountId
    ) async throws {
        record(.payment(id))
    }

    func paymentStatuses(productId _: ProductId, id: PaymentRequestId) -> AnyAsyncSequence<ExternalPaymentStatus> {
        record(.followPayment(id))
        return payments.stream.eraseToAnyAsyncSequence()
    }

    func acceptTopUp(
        productId _: ProductId,
        id: PaymentTopUpId,
        amount _: Balance,
        source _: PaymentTopUpSource
    ) async throws {
        record(.topUp(id))
    }

    func topUpStatuses(
        productId _: ProductId,
        id: PaymentTopUpId
    ) async throws -> AnyAsyncSequence<IncomingPaymentStatus> {
        record(.followTopUp(id))
        return topUps.stream.eraseToAnyAsyncSequence()
    }

    private func record(_ call: Call) {
        lock.withLock { recorded.append(call) }
    }
}
