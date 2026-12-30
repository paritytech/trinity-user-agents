import struct TrUAPIHost.ProductId
import AsyncExtensions
import BigInt
import Coinage
import Foundation
import KeyDerivation
import Products
import SubstrateSdk
@testable import polkadot_app

/// A coinage that is throttled until ``setUp()``: asks for the denomination context wait for it.
actor ThrottledCoinageService: CoinageServicing {
    nonisolated let incomingPaymentService: any IncomingPaymentServicing

    private let requests = AsyncStream<Void>.makeStream()
    private var waiting: [CheckedContinuation<DenominationBreakdownContext, Never>] = []
    private(set) var balanceAsks = 0

    init(incomingPaymentService: any IncomingPaymentServicing) {
        self.incomingPaymentService = incomingPaymentService
    }

    nonisolated func waitForContextRequest() async {
        _ = await requests.stream.first { _ in true }
    }

    func setUp() {
        let context = DenominationBreakdownContext(unit: 1, precision: 2, maxExponent: 10, minExponent: 0)
        waiting.forEach { $0.resume(returning: context) }
        waiting = []
    }

    func denominationContext() async throws -> DenominationBreakdownContext {
        await withCheckedContinuation { continuation in
            waiting.append(continuation)
            requests.continuation.yield()
        }
    }

    func coinageBalanceService() async throws -> CoinageBalanceServiceProtocol {
        balanceAsks += 1
        return StubCoinageBalanceService()
    }

    // MARK: - Not asked by these tests

    nonisolated var ongoingTransferService: any OngoingTransferServicing { fatalError("unused") }
    nonisolated var txService: any CoinageTxServicing { fatalError("unused") }
    nonisolated var claimCoinsService: any ClaimCoinsServicing { fatalError("unused") }
    nonisolated var reclaimCoinsService: any ReclaimCoinsServicing { fatalError("unused") }
    nonisolated var transferStatusService: any CoinageTransferStatusServicing { fatalError("unused") }
    nonisolated var externalPaymentService: any ExternalPaymentServicing { fatalError("unused") }
    nonisolated var backedUpInstallationProvider: any CoinageBackedUpInstallationProviding { fatalError("unused") }

    func setup(with _: AssetProtocol) async throws { fatalError("unused") }
    func throttle() async { fatalError("unused") }
    func loadVouchers(amount _: BigUInt, externalAssetHolder _: any WalletManaging) async throws -> BigUInt {
        fatalError("unused")
    }

    func previewExternalPayment(for _: BigUInt) async throws -> ExternalPaymentPreview { fatalError("unused") }
    func canExecuteExternalPaymentPrivately(amount _: BigUInt) async throws -> Bool { fatalError("unused") }

    func initiateExternalPayment(
        productId _: ProductId?,
        paymentId _: String,
        amountInPlanks _: Balance,
        destination _: AccountId
    ) async throws {
        fatalError("unused")
    }

    nonisolated func subscribeExternalPaymentStatus(
        productId _: ProductId?,
        paymentId _: String
    ) -> AnyAsyncSequence<ExternalPaymentStatus> {
        fatalError("unused")
    }

    func previewTransfer(for _: BigUInt) async throws -> TransferPreview { fatalError("unused") }

    func executeTransfer(result _: CoinSelectionResult, groupId _: CoinageTxGroupId) async throws -> PreparedTransfer {
        fatalError("unused")
    }

    nonisolated func subscribeBackupProgress() -> AnyAsyncSequence<BackupProgress> { fatalError("unused") }
    func deepSearchBackup() async { fatalError("unused") }
    func markBackupAsCompleted() async { fatalError("unused") }

    nonisolated func subscribeAccountBackupStatus() -> AnyAsyncSequence<CoinageAccountBackupStatus> {
        fatalError("unused")
    }

    nonisolated func subscribeAwaitingInstallationBackup() -> AnyAsyncSequence<Bool> { fatalError("unused") }
    func recoverSpentCoinsOnChain() async throws -> BigUInt { fatalError("unused") }
}

/// Holds ten planks spendable.
private final class StubCoinageBalanceService: CoinageBalanceServiceProtocol {
    var balanceStream: AnyAsyncSequence<CoinageBalance> {
        let balance = CoinageBalance(
            availablePrivate: 10,
            gainingPrivacy: .init(amount: 0, canSpendWithConfirmation: true),
            pending: 0
        )
        return AsyncStream { continuation in
            continuation.yield(balance)
            continuation.finish()
        }.eraseToAnyAsyncSequence()
    }

    var summaryStream: AnyAsyncSequence<CoinageSummary> { fatalError("unused") }
    var denominationContext: DenominationBreakdownContext { fatalError("unused") }

    func start() {}
    func stop() {}
}

/// Records the amounts it accepts.
final class RecordingIncomingPaymentService: IncomingPaymentServicing, @unchecked Sendable {
    private let lock = NSLock()
    private var recorded: [Balance] = []

    var accepted: [Balance] {
        lock.withLock { recorded }
    }

    func accept(
        amount: Balance,
        descriptor _: IncomingPaymentSourceDescriptor,
        paymentId _: IncomingPaymentId,
        productId _: ProductId
    ) async throws {
        lock.withLock { recorded.append(amount) }
    }

    func subscribeStatus(
        for _: IncomingPaymentId,
        productId _: ProductId
    ) async throws -> AnyAsyncSequence<IncomingPaymentStatus> {
        fatalError("unused")
    }

    func setup(with _: DenominationBreakdownContext) async {}
    func throttle() async {}
}

struct UnusedApprovalRequester: PaymentApprovalRequesting {
    func requestApproval(
        productId _: ProductId,
        amount _: Balance,
        destination _: AccountId
    ) async -> PaymentApprovalDecision {
        fatalError("unused")
    }
}

struct UnusedPrivacyConfirmer: PaymentPrivacyConfirming {
    func confirmGainingPrivacySpend(amount _: Balance) async -> Bool {
        fatalError("unused")
    }
}
