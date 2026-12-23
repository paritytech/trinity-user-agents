import Coinage
import Foundation
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The Core outlives Dashboard sessions and asks for each payment once, so what it asked must
/// survive a change of session. A wrong answer here tells a product its user's money is lost.
@Suite(.timeLimit(.minutes(1)))
struct RustPaymentsBridgeSessionTests {
    private static let paymentId = Data(repeating: 1, count: 32)
    private static let waits = "waits for a Dashboard session"

    private let logger = RecordingLogger()
    private let receiver = RecordingPaymentStatusReceiver()
    private let bridge: RustPaymentsBridge

    init() {
        bridge = RustPaymentsBridge(
            logger: logger,
            diagnostics: ProductPaymentDiagnostics(
                recorder: RecordingHostEventRecorder(),
                breadcrumbs: RecordingHostBreadcrumbRecorder(),
                origin: testHostEventOrigin
            )
        )
        bridge.report(to: receiver)
    }

    @Test(arguments: [
        (Ask.topUp, MockProductPayments.Call.topUp(paymentId)),
        (.payment, .consent),
        (.followBalance, .followBalance)
    ])
    func aCallMadeWhileDetachedRunsOnTheNextSession(ask: Ask, expected: MockProductPayments.Call) async throws {
        let session = MockProductPayments()
        let call = Task { [bridge] in try await ask.send(to: bridge) }
        defer { call.cancel() }

        try await logger.waitForLine(containing: Self.waits)
        bridge.attach(session)

        #expect(try await session.nextCall() == expected)
    }

    @Test
    func aWaitingCallCanBeCancelled() async throws {
        let call = Task { [bridge] in try await Ask.topUp.send(to: bridge) }
        try await logger.waitForLine(containing: Self.waits)

        call.cancel()

        await #expect(throws: CancellationError.self) {
            try await withTimeout(.hangGuard) { try await call.value }
        }
    }

    @Test
    func aPaymentStillCheckingTheBalanceMovesToTheNextSession() async throws {
        let first = MockProductPayments(hasBalance: false)
        let second = MockProductPayments()
        bridge.attach(first)
        let call = Task { [bridge] in try await Ask.payment.send(to: bridge) }
        defer { call.cancel() }
        #expect(try await first.nextCall() == .checkBalance)

        bridge.detach()
        bridge.attach(second)

        #expect(try await second.nextCall() == .consent)
        #expect(first.calls == [.checkBalance])
    }

    @Test
    func aStartedPaymentFinishesOnTheSessionItStartedWith() async throws {
        let first = MockProductPayments()
        let second = MockProductPayments()
        bridge.attach(first)
        let call = Task { [bridge] in try await Ask.payment.send(to: bridge) }
        #expect(try await first.nextCall() == .consent)

        bridge.detach()
        bridge.attach(second)
        first.consents.continuation.yield(true)
        try await withTimeout(.hangGuard) { try await call.value }

        #expect(first.calls == [.consent, .payment(Self.paymentId)])
        #expect(second.calls.isEmpty)
    }

    @Test
    func aTopUpFollowContinuesOnTheNextSession() async throws {
        let first = MockProductPayments()
        let second = MockProductPayments()
        bridge.attach(first)
        let follow = Task { [bridge] in try await Ask.followTopUp.send(to: bridge) }
        first.topUps.continuation.yield(.claiming)
        #expect(try await receiver.nextReport() == .topUp(.claiming))

        bridge.detach()
        first.topUps.continuation.finish(throwing: EngineStopped())
        bridge.attach(second)
        second.topUps.continuation.yield(.claimed(finalized: true))

        #expect(try await receiver.nextReport() == .topUp(.claimed(finalized: true)))
        try await withTimeout(.hangGuard) { try await follow.value }
    }

    @Test
    func aPaymentFollowContinuesOnTheNextSession() async throws {
        let first = MockProductPayments()
        let second = MockProductPayments()
        bridge.attach(first)
        let follow = Task { [bridge] in try await Ask.followPayment.send(to: bridge) }
        first.payments.continuation.yield(.processing)
        #expect(try await receiver.nextReport() == .payment(.processing))

        bridge.detach()
        first.payments.continuation.finish()
        bridge.attach(second)
        second.payments.continuation.yield(.completed)

        #expect(try await receiver.nextReport() == .payment(.completed))
        try await withTimeout(.hangGuard) { try await follow.value }
    }

    @Test
    func theBalanceFollowContinuesOnTheNextSession() async throws {
        let first = MockProductPayments()
        let second = MockProductPayments()
        bridge.attach(first)
        let follow = Task { [bridge] in try await Ask.followBalance.send(to: bridge) }
        defer { follow.cancel() }
        first.balances.continuation.yield(balance(5))
        #expect(try await receiver.nextReport() == .balance("5"))

        bridge.detach()
        bridge.attach(second)
        second.balances.continuation.yield(balance(7))

        #expect(try await receiver.nextReport() == .balance("7"))
    }

    /// Before it starts a funding provider's top-up or payment, the core follows its id to see whether the
    /// engine holds it, and reads silence as yes. A deposit made during a transfer would be refused for good.
    @Test
    func aFollowFirstAskedWhileDetachedFailsRatherThanStaysSilent() async throws {
        await #expect(throws: HostPaymentTopUpStatusSubscribeError.self) {
            try await withTimeout(.hangGuard) { [bridge] in try await Ask.followTopUp.send(to: bridge) }
        }
        await #expect(throws: HostPaymentStatusSubscribeError.self) {
            try await withTimeout(.hangGuard) { [bridge] in try await Ask.followPayment.send(to: bridge) }
        }
    }

    @Test
    func aStreamThatEndsWhileAttachedEndsTheFollow() async throws {
        let session = MockProductPayments()
        bridge.attach(session)
        session.topUps.continuation.finish()

        try await withTimeout(.hangGuard) { [bridge] in try await Ask.followTopUp.send(to: bridge) }

        #expect(session.calls == [.followTopUp(Self.paymentId)])
    }

    @Test
    func aFollowOfAnUnknownPaymentIsStillAnsweredNotFound() async throws {
        let session = MockProductPayments()
        bridge.attach(session)
        session.payments.continuation.finish(throwing: ExternalPaymentError.notFound)

        await #expect(throws: HostPaymentStatusSubscribeError.PaymentNotFound) {
            try await withTimeout(.hangGuard) { [bridge] in try await Ask.followPayment.send(to: bridge) }
        }
    }

    @Test
    func anInvalidAmountIsRefusedWithoutWaiting() async throws {
        await #expect(throws: HostPaymentError.InvalidAmount) {
            try await withTimeout(.hangGuard) { [bridge] in try await Ask.zeroPayment.send(to: bridge) }
        }
        await #expect(throws: TrUAPIHostPaymentTopUpError.InvalidAmount) {
            try await withTimeout(.hangGuard) { [bridge] in try await Ask.zeroTopUp.send(to: bridge) }
        }
    }
}

extension RustPaymentsBridgeSessionTests {
    /// What the core asks of the bridge.
    enum Ask {
        case topUp
        case payment
        case zeroPayment
        case zeroTopUp
        case followTopUp
        case followPayment
        case followBalance

        func send(to bridge: RustPaymentsBridge) async throws {
            let productId = try ProductId("example.dot")
            let id = RustPaymentsBridgeSessionTests.paymentId

            switch self {
            case .topUp:
                try await bridge.topUp(productId: productId, request: topUpRequest(id: id, amount: "10"))
            case .zeroTopUp:
                try await bridge.topUp(productId: productId, request: topUpRequest(id: id, amount: "0"))
            case .payment:
                try await bridge.requestPayment(productId: productId, request: paymentRequest(id: id, amount: "10"))
            case .zeroPayment:
                try await bridge.requestPayment(productId: productId, request: paymentRequest(id: id, amount: "0"))
            case .followTopUp:
                try await bridge.followTopUp(productId: productId, id: id)
            case .followPayment:
                try await bridge.followPayment(productId: productId, id: id)
            case .followBalance:
                try await bridge.followBalance()
            }
        }

        private func topUpRequest(id: Data, amount: String) -> HostPaymentTopUpRequest {
            HostPaymentTopUpRequest(
                into: nil,
                amount: amount,
                source: .privateKey(sr25519SecretKey: Data(repeating: 2, count: 64)),
                id: id
            )
        }

        private func paymentRequest(id: Data, amount: String) -> HostPaymentRequest {
            HostPaymentRequest(from: nil, amount: amount, destination: Data(repeating: 3, count: 32), id: id)
        }
    }
}

private extension RustPaymentsBridgeSessionTests {
    struct EngineStopped: Error {}

    func balance(_ available: UInt) -> CoinageBalance {
        CoinageBalance(
            availablePrivate: .init(available),
            gainingPrivacy: .init(amount: 0, canSpendWithConfirmation: true),
            pending: 0
        )
    }
}
