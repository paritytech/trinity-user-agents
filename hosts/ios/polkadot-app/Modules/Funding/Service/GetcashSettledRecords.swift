import Coinage
import Foundation
import SubstrateSdk
import TrUAPIHost

protocol GetcashRecordsProviding: Sendable {
    func settledTopUps(productId: ProductId) async throws -> [SettledTopUp]
    func settledPayments(productId: ProductId) async throws -> [SettledPayment]
}

/// The top-ups and payments the app settled for a product, as the core takes them for its funding history.
struct GetcashSettledRecords: GetcashRecordsProviding {
    let topUps: IncomingPaymentStoring
    let payments: ExternalPaymentStoring

    func settledTopUps(productId: ProductId) async throws -> [SettledTopUp] {
        try await topUps.fetchSettledPayments(productId: productId).compactMap(SettledTopUp.init(payment:))
    }

    func settledPayments(productId: ProductId) async throws -> [SettledPayment] {
        try await payments.fetchTerminalPayments(productId: productId).compactMap(SettledPayment.init(payment:))
    }
}

extension SettledTopUp {
    init?(payment: IncomingPayment) {
        let credited: Balance
        switch payment.outcome {
        case .claimed:
            credited = payment.amount
        case let .claimedPartially(actualClaimed):
            credited = actualClaimed
        case .notClaimed:
            credited = 0
        case nil:
            return nil
        }
        self.init(
            id: payment.paymentId,
            amount: payment.amount.units,
            startedAtMs: payment.createdAt.unixMilliseconds,
            credited: credited.units
        )
    }
}

extension SettledPayment {
    init?(payment: ExternalPayment) {
        let paid: Balance
        switch payment.stage {
        case .completed,
             .partiallyCompleted:
            paid = payment.settledInPlanks
        case .failed:
            paid = 0
        case .plan,
             .onboardCoins,
             .offboardVouchers:
            return nil
        }
        self.init(
            id: payment.paymentId,
            amount: payment.amountInPlanks.units,
            destination: payment.destination,
            createdAtMs: payment.createdAt.unixMilliseconds,
            settledAtMs: payment.updatedAt.unixMilliseconds,
            paid: paid.units
        )
    }
}

private extension Date {
    var unixMilliseconds: UInt64 {
        UInt64(max(timeIntervalSince1970, 0) * 1000)
    }
}
