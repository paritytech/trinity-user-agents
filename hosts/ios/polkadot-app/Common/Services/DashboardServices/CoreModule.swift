import Foundation
import Products

/// The Core and everything that must live as long as it does. One per app process: a Dashboard session
/// attaches when it starts and detaches when all its services stop, and the Core keeps running in between.
final class CoreModule {
    let runtimeProvider: TrUAPIHostRuntimeProvider
    let workerRuntimeProvider: ProductWorkerRuntimeProvider
    let workerContexts: ProductWorkerContexts
    let productFileProvider: ChatProductFileProviding
    let fundingService: FundingServiceProtocol
    let stackNotices: StackNoticePresenter
    private let logger: LoggerProtocol

    init(
        runtimeProvider: TrUAPIHostRuntimeProvider,
        workerContexts: ProductWorkerContexts,
        productFileProvider: ChatProductFileProviding,
        fundingService: FundingServiceProtocol,
        stackNotices: StackNoticePresenter,
        logger: LoggerProtocol
    ) {
        self.runtimeProvider = runtimeProvider
        workerRuntimeProvider = ProductWorkerRuntimeProvider(host: runtimeProvider)
        self.workerContexts = workerContexts
        self.productFileProvider = productFileProvider
        self.fundingService = fundingService
        self.stackNotices = stackNotices
        self.logger = logger
    }

    /// Builds the Core off the caller's thread rather than on first use: it resumes the funding sessions a
    /// provider was still working on when it starts. On a Core that runs, signs in a wallet that changed.
    func start() {
        Task.detached { [runtimeProvider, logger] in
            do {
                _ = try runtimeProvider.sharedRuntime()
            } catch {
                logger.error("[truapi] starting the core failed: \(error)")
            }
        }
    }

    func attach(paymentsSupport: PaymentsSupport) {
        runtimeProvider.attach(paymentsSupport: paymentsSupport)
    }

    func detach() {
        runtimeProvider.detach()
        fundingService.dismissPendingRequests()
    }
}
