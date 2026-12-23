import AsyncExtensions
import Foundation
import BigInt
import Coinage
import Products
import IssueMonitoring
import TrUAPIHost

/// Serves the Rust core's top-up, payment and balance platforms from the engines the JS bridge
/// uses, through the same ``ProductPayments`` steps. Installed once on the shared runtime, which
/// takes its payment callbacks only once, while each Dashboard session attaches its own payments.
///
/// A call made while no session is attached waits for the next one, then runs on that session's
/// payments to its end, even past a detach.
///
/// The core checks the session, the source keys and balance access itself, so none of that is
/// repeated here, and a short balance is always `InsufficientBalance`: the core turns it into
/// `Rejected` for a product without balance access. Amounts arrive as decimal strings, so they are
/// still parsed here, and one that does not parse to a positive number is `InvalidAmount`.
///
/// The core decides which ids and when the balance to follow, and keeps the latest status of each.
/// A follow call streams the engine's statuses to the runtime until a final one or the stream's end.
/// The core never asks again for a follow that is open, and takes one that ends early as a payment
/// that failed, so a follow stays open across a detach and continues on the next session's engine.
final class RustPaymentsBridge: TopUpHostBridge, PaymentHostBridge, BalanceHostBridge, @unchecked Sendable {
    private let slot = ProductPaymentsSlot()
    private let logger: LoggerProtocol
    private let diagnostics: ProductPaymentDiagnostics
    private let target = StatusTarget()

    init(
        logger: LoggerProtocol,
        diagnostics: ProductPaymentDiagnostics = ProductPaymentDiagnostics(
            recorder: IssueMonitoringFactory.createHostEventRecorder(),
            breadcrumbs: IssueMonitoringFactory.createHostBreadcrumbRecorder()
        )
    ) {
        self.logger = logger
        self.diagnostics = diagnostics
    }

    /// Serve `runtime`'s payment platforms.
    func install(on runtime: TrUAPIHostRuntime) {
        report(to: runtime)

        runtime.setTopUp(self)
        runtime.setPayments(self)
        runtime.setBalance(self)
    }

    /// Push the statuses of every follow to `receiver`.
    func report(to receiver: ProductPaymentStatusReceiving) {
        target.receiver = receiver
    }

    func attach(_ payments: any ProductPaymentServing) {
        slot.attach(payments)
    }

    func detach() {
        slot.detach()
    }

    // MARK: - TopUpHostBridge

    func topUp(productId: ProductId, request: HostPaymentTopUpRequest) async throws {
        guard request.into == nil else {
            throw TrUAPIHostPaymentTopUpError.Unknown(reason: Self.onlyMainPurse)
        }
        guard let amount = BigUInt(request.amount), amount > 0 else {
            throw TrUAPIHostPaymentTopUpError.InvalidAmount
        }
        guard let source = try? request.source.toAppSource() else {
            throw TrUAPIHostPaymentTopUpError.InvalidSource
        }

        let payments = try await nextAttachment().payments
        do {
            try await payments.acceptTopUp(productId: productId, id: request.id, amount: amount, source: source)
        } catch {
            logger.error("[truapi] top-up could not be registered: \(error)")
            throw Self.codedTopUpError(error, productId: productId, diagnostics: diagnostics)
        }
    }

    func followTopUp(productId: ProductId, id: Data) async throws {
        do {
            try await follow {
                try await $0.topUpStatuses(productId: productId, id: id)
            } untilFinal: { [target] status in
                try target.receiver?.notifyTopUpStatus(productId: productId, id: id, status: status.wireStatus)
                return status.isTerminal
            }
        } catch IncomingPaymentError.notFound {
            throw HostPaymentTopUpStatusSubscribeError.TopUpNotFound
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            logger.error("[truapi] top-up status stream failed: \(error)")
            diagnostics.streamFailed(stream: .topUp, error: error, productId: productId)
            throw HostPaymentTopUpStatusSubscribeError.Unknown(reason: Self.statusUnavailable)
        }
    }

    // MARK: - PaymentHostBridge

    func requestPayment(productId: ProductId, request: HostPaymentRequest) async throws {
        guard request.from == nil else {
            throw HostPaymentError.Unknown(reason: Self.onlyMainPurse)
        }
        guard let amount = BigUInt(request.amount), amount > 0 else {
            throw HostPaymentError.InvalidAmount
        }

        do {
            let payments = try await paymentsCovering(amount)
            guard try await payments.awaitUserConsent(
                productId: productId,
                amount: amount,
                destination: request.destination
            ) else {
                throw HostPaymentError.Rejected
            }
            try await payments.initiatePayment(
                productId: productId,
                id: request.id,
                amount: amount,
                destination: request.destination
            )
        } catch let error as HostPaymentError {
            throw error
        } catch ExternalPaymentError.alreadyExists {
            throw HostPaymentError.AlreadyExists
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            logger.error("[truapi] payment could not be started: \(error)")
            diagnostics.requestFailed(productId: productId, request: .payment, error: error)
            throw HostPaymentError.Unknown(reason: Self.paymentFailed)
        }
    }

    func followPayment(productId: ProductId, id: Data) async throws {
        do {
            try await follow {
                $0.paymentStatuses(productId: productId, id: id)
            } untilFinal: { [target, diagnostics] status in
                let wire = status.wireStatus
                if case .failed = wire { diagnostics.failed(productId: productId) }
                try target.receiver?.notifyPaymentStatus(productId: productId, id: id, status: wire)
                return wire.isFinal
            }
        } catch ExternalPaymentError.notFound {
            throw HostPaymentStatusSubscribeError.PaymentNotFound
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            logger.error("[truapi] payment status stream failed: \(error)")
            diagnostics.streamFailed(stream: .payment, error: error, productId: productId)
            throw HostPaymentStatusSubscribeError.Unknown(reason: Self.statusUnavailable)
        }
    }

    // MARK: - BalanceHostBridge

    func followBalance() async throws {
        do {
            try await follow {
                try await $0.balanceStream()
            } untilFinal: { [target] balance in
                target.receiver?.notifyBalance(available: String(balance.spendableByPayment))
                return false
            }
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            logger.warning("[truapi] balance stream failed: \(error)")
            diagnostics.streamFailed(stream: .balance, error: error)
            throw HostRejection.Rejected(reason: Self.balanceUnavailable)
        }
    }
}

// MARK: - Attached payments

private extension RustPaymentsBridge {
    typealias Attachment = ProductPaymentsSlot.Attachment

    /// The attached session's payments, or the next session's when none is attached.
    func nextAttachment() async throws -> Attachment {
        if let current = slot.current { return current }

        logger.debug("[truapi] a payment call waits for a Dashboard session")
        for await case let attachment? in slot.changes() {
            return attachment
        }
        throw CancellationError()
    }

    /// The payments of the session that can pay `amount`. Nothing has started while the balance is
    /// checked, so a check cut off by a detach starts over on the next session.
    func paymentsCovering(_ amount: BigUInt) async throws -> any ProductPaymentServing {
        while true {
            try Task.checkCancellation()
            let attachment = try await nextAttachment()
            let canSpend = try await whileAttached(attachment) {
                try await attachment.payments.canSpend(amount)
            }
            guard let canSpend, slot.current === attachment else { continue }
            guard canSpend else { throw HostPaymentError.InsufficientBalance }

            return attachment.payments
        }
    }

    /// Hands each value of `stream` to `untilFinal` until it answers true or the stream ends,
    /// starting over on the next session's payments whenever the attached session is replaced.
    func follow<Value>(
        _ stream: @escaping @Sendable (any ProductPaymentServing) async throws -> AnyAsyncSequence<Value>,
        untilFinal: @escaping @Sendable (Value) throws -> Bool
    ) async throws {
        var isDone = false
        while !isDone {
            let attachment = try await nextAttachment()
            isDone = try await whileAttached(attachment) { [slot] in
                for try await value in try await stream(attachment.payments) {
                    guard slot.current === attachment else { return false }
                    if try untilFinal(value) { return true }
                }
                return slot.current === attachment
            } ?? false
            try Task.checkCancellation()
        }
    }

    /// The result of `work`, which is cancelled once `attachment` is replaced. Nil when it was cut
    /// off that way: what a stopping session's engine fails with is not an answer.
    func whileAttached<Output: Sendable>(
        _ attachment: Attachment,
        _ work: @escaping @Sendable () async throws -> Output
    ) async throws -> Output? {
        try await withThrowingTaskGroup(of: Output?.self) { [slot] group in
            group.addTask {
                do {
                    return try await work()
                } catch where slot.current !== attachment {
                    return nil
                }
            }
            group.addTask {
                for await current in slot.changes() where current !== attachment {
                    break
                }
                return nil
            }

            // Both are awaited, so a final status pushed during a detach still counts.
            let first = try await group.next() ?? nil
            group.cancelAll()
            let second = try await group.next() ?? nil
            return first ?? second
        }
    }
}

// MARK: - Wire reasons

private extension RustPaymentsBridge {
    /// What a product is told on an unclassified failure. The real error is logged; a CoreData or
    /// Keychain dump is not for product scripts.
    static let topUpRegistrationFailed = "top-up could not be registered"
    static let paymentFailed = "payment could not be started"
    static let balanceUnavailable = "balance is unavailable"
    static let onlyMainPurse = "only the main purse is supported"
    static let statusUnavailable = "status is unavailable"
    static let paymentDidNotComplete = "payment did not complete"
}

extension RustPaymentsBridge {
    /// The coded error a top-up that did not start reaches the product as, reporting the remainder
    /// the mapping could not name.
    ///
    /// A failure the host has a case for, such as a busy source or a duplicate id, is answered as
    /// that case and raises no marker, so what reaches Sentry is only what nothing here accounts
    /// for. Kept apart from the call so the reporting rule can be read and tested on its own.
    static func codedTopUpError(
        _ error: any Error,
        productId: ProductId,
        diagnostics: ProductPaymentDiagnostics
    ) -> TrUAPIHostPaymentTopUpError {
        let coded = TrUAPIHostPaymentTopUpError(error, unknownReason: topUpRegistrationFailed)

        if case .Unknown = coded {
            diagnostics.requestFailed(productId: productId, request: .topUp, error: error)
        }

        return coded
    }
}

// MARK: - Status target

/// Takes the statuses and the balance a follow reports.
protocol ProductPaymentStatusReceiving: AnyObject, Sendable {
    func notifyTopUpStatus(productId: ProductId, id: Data, status: HostPaymentTopUpStatusSubscribeItem) throws
    func notifyPaymentStatus(productId: ProductId, id: Data, status: HostPaymentStatusSubscribeItem) throws
    func notifyBalance(available: String)
}

extension TrUAPIHostRuntime: ProductPaymentStatusReceiving {}

/// Where statuses are pushed to, held weakly: the runtime retains this bridge.
private final class StatusTarget: @unchecked Sendable {
    private let lock = NSLock()
    private weak var storedReceiver: ProductPaymentStatusReceiving?

    var receiver: ProductPaymentStatusReceiving? {
        get { lock.withLock { storedReceiver } }
        set { lock.withLock { storedReceiver = newValue } }
    }
}

// MARK: - Wire mapping

private extension TrUAPIHostPaymentTopUpSource {
    func toAppSource() throws -> Products.PaymentTopUpSource {
        switch self {
        case let .productAccount(derivationIndex):
            try .productAccount(derivationIndex: derivationIndex.toSelector())
        case let .privateKey(secretKey):
            .privateKey(secretKey)
        case let .coins(secretKeys):
            .coins(secretKeys: secretKeys)
        }
    }
}

private extension TrUAPIHostPaymentTopUpError {
    /// The coded error for `error`; anything that is not a classified `IncomingPaymentError` becomes
    /// `Unknown` with the generic `unknownReason` rather than the error's own description.
    init(_ error: any Error, unknownReason: String) {
        if error is ProductTopUpSourceError {
            self = .InvalidSource
            return
        }
        switch error as? IncomingPaymentError {
        case .alreadyExists: self = .AlreadyExists
        case .invalidSource: self = .InvalidSource
        case .sourceBusy: self = .SourceBusy
        case .invalidAmount: self = .InvalidAmount
        case .notFound,
             .unknown,
             .none: self = .Unknown(reason: unknownReason)
        }
    }
}

private extension IncomingPaymentStatus {
    var wireStatus: HostPaymentTopUpStatusSubscribeItem {
        switch self {
        case .detecting: .detecting
        case .claiming: .claiming
        case let .claimed(finalized): .claimed(finalized: finalized)
        case let .claimedPartially(actualClaimed): .claimedPartially(actualClaimed: String(actualClaimed))
        case .notClaimed: .notClaimed
        }
    }
}

private extension ExternalPaymentStatus {
    var wireStatus: HostPaymentStatusSubscribeItem {
        switch self {
        case .processing: .processing
        case .completed: .completed
        case let .partiallyCompleted(settled): .claimedPartially(actualClaimed: String(settled))
        // The engine's reason can name a shortfall the core masks; products get a fixed one.
        case .failed: .failed(reason: RustPaymentsBridge.paymentDidNotComplete)
        }
    }
}

private extension HostPaymentStatusSubscribeItem {
    /// `Completed`, `Failed` and `ClaimedPartially` do not change again.
    var isFinal: Bool {
        switch self {
        case .processing: false
        case .completed,
             .failed,
             .claimedPartially: true
        }
    }
}
