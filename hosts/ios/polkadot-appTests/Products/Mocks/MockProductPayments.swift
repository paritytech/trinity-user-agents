import struct TrUAPIHost.ProductId
import AsyncExtensions
import Coinage
import Foundation
import Products
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import SubstrateSdk
@testable import polkadot_app

/// One Dashboard session's payments: records every ask in order and streams what the test pushes.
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
    /// Each payment waits for one answer.
    let consents = AsyncStream<Bool>.makeStream()

    /// A session stopped before its first balance: the check waits until it is cancelled.
    private let hasBalance: Bool
    private let lock = NSLock()
    private var recorded: [Call] = []
    private let callStream = AsyncStream<Call>.makeStream()

    init(hasBalance: Bool = true) {
        self.hasBalance = hasBalance
    }

    var calls: [Call] {
        lock.withLock { recorded }
    }

    /// The oldest call not returned yet, waiting for it if needed.
    func nextCall() async throws -> Call? {
        try await withTimeout(.hangGuard) { [stream = callStream.stream] in
            await stream.first { _ in true }
        }
    }

    func balanceStream() async throws -> AnyAsyncSequence<CoinageBalance> {
        record(.followBalance)
        return balances.stream.eraseToAnyAsyncSequence()
    }

    func canSpend(_: Balance) async throws -> Bool {
        guard !hasBalance else { return true }

        record(.checkBalance)
        let (stream, continuation) = AsyncStream<Void>.makeStream()
        for await _ in stream {}
        continuation.finish()
        throw CancellationError()
    }

    func awaitUserConsent(productId _: ProductId, amount _: Balance, destination _: AccountId) async throws -> Bool {
        record(.consent)
        return await consents.stream.first { _ in true } ?? false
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
        callStream.continuation.yield(call)
    }
}
