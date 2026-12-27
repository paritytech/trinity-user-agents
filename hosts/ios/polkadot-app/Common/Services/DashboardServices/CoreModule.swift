import Coinage
import DurableTransactions
import Foundation
import Products

/// The app's coinage, with the durable transaction engine and allowance managers it shares with the
/// other domains. Coordinators start and throttle it.
struct CoreCoinage {
    let paymentsSupport: PaymentsSupport
    let durableTransactionEngine: DurableTxServices
    let allowanceManagerFacade: AllowanceManagerFacade
}

/// The Core and everything that must live as long as it does: one per app process, until a factory
/// reset drops it. Dashboard sessions come and go over it.
final class CoreModule {
    let runtimeProvider: TrUAPIHostRuntimeProvider
    let workerRuntimeProvider: ProductWorkerRuntimeProvider
    let workerContexts: ProductWorkerContexts
    let productFileProvider: ChatProductFileProviding
    let fundingService: FundingServiceProtocol
    let stackNotices: StackNoticePresenter
    let coinage: CoreCoinage
    private let logger: LoggerProtocol

    @MainActor private var coinageThrottle: Task<Void, Never>?

    init(
        runtimeProvider: TrUAPIHostRuntimeProvider,
        coinage: CoreCoinage,
        workerContexts: ProductWorkerContexts,
        productFileProvider: ChatProductFileProviding,
        fundingService: FundingServiceProtocol,
        stackNotices: StackNoticePresenter,
        logger: LoggerProtocol
    ) {
        self.runtimeProvider = runtimeProvider
        workerRuntimeProvider = ProductWorkerRuntimeProvider(host: runtimeProvider)
        self.coinage = coinage
        self.workerContexts = workerContexts
        self.productFileProvider = productFileProvider
        self.fundingService = fundingService
        self.stackNotices = stackNotices
        self.logger = logger
    }

    /// Builds the Core off the caller's thread rather than on first use: it resumes the funding sessions a
    /// provider was still working on when it starts.
    func start() {
        Task.detached { [runtimeProvider, logger] in
            do {
                _ = try runtimeProvider.sharedRuntime()
            } catch {
                logger.error("[truapi] starting the core failed: \(error)")
            }
        }
    }

    /// Throttles the coinage once `settle` returns, after any throttle still under way.
    @MainActor
    func throttleCoinage(after settle: @escaping () async -> Void) {
        let previous = coinageThrottle
        let coinageService = coinage.paymentsSupport.coinageService
        coinageThrottle = Task {
            await previous?.value
            await settle()
            await coinageService.throttle()
        }
    }

    /// The next setup and a factory reset wait here, so a late throttle cannot land after them.
    @MainActor
    func awaitCoinageThrottle() async {
        await coinageThrottle?.value
    }
}
