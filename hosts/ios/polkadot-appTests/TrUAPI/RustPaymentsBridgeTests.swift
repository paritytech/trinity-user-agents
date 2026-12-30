import Coinage
import Foundation
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import polkadot_app

/// A wrong answer here tells a product its user's money is lost, or moves money nobody asked for.
@Suite(.timeLimit(.minutes(1)))
struct RustPaymentsBridgeTests {
    private let payments = MockProductPayments()
    private let paymentId = Data(repeating: 1, count: 32)

    @Test
    func aShortBalanceIsRefusedBeforeAskingTheUser() async throws {
        let payments = MockProductPayments(hasBalance: false)

        await #expect(throws: HostPaymentError.InsufficientBalance) {
            try await makeBridge(payments).requestPayment(
                productId: productId(),
                request: paymentRequest(amount: "10")
            )
        }
        #expect(payments.calls == [.checkBalance])
    }

    @Test
    func anInvalidAmountIsRefused() async throws {
        await #expect(throws: HostPaymentError.InvalidAmount) {
            try await makeBridge(payments).requestPayment(
                productId: productId(),
                request: paymentRequest(amount: "0")
            )
        }
        #expect(payments.calls.isEmpty)
    }

    @Test
    func aStreamThatEndsEndsTheFollow() async throws {
        payments.topUps.continuation.finish()

        try await withTimeout(.hangGuard) { [bridge = makeBridge(payments), paymentId] in
            try await bridge.followTopUp(productId: ProductId("example.dot"), id: paymentId)
        }

        #expect(payments.calls == [.followTopUp(paymentId)])
    }

    @Test
    func aFollowOfAnUnknownPaymentIsAnsweredNotFound() async throws {
        payments.payments.continuation.finish(throwing: ExternalPaymentError.notFound)

        await #expect(throws: HostPaymentStatusSubscribeError.PaymentNotFound) {
            try await withTimeout(.hangGuard) { [bridge = makeBridge(payments), paymentId] in
                try await bridge.followPayment(productId: ProductId("example.dot"), id: paymentId)
            }
        }
    }
}

private extension RustPaymentsBridgeTests {
    func makeBridge(_ payments: MockProductPayments) -> RustPaymentsBridge {
        RustPaymentsBridge(
            payments: payments,
            logger: MockLogger(),
            diagnostics: ProductPaymentDiagnostics(
                recorder: RecordingHostEventRecorder(),
                breadcrumbs: RecordingHostBreadcrumbRecorder(),
                origin: testHostEventOrigin
            )
        )
    }

    func productId() throws -> ProductId {
        try ProductId("example.dot")
    }

    func paymentRequest(amount: String) -> HostPaymentRequest {
        HostPaymentRequest(from: nil, amount: amount, destination: Data(repeating: 3, count: 32), id: paymentId)
    }
}
