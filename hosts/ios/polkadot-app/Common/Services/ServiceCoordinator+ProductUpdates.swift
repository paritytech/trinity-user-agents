import Foundation
import FoundationExt
import IssueMonitoring
import Products

extension ServiceCoordinator {
    static func registerProductUpdates(
        contentLoader: ProductContentLoading,
        workerReloader: ProductWorkerReloading,
        iconFactory: ProductIconViewModelMaking,
        logger: LoggerProtocol
    ) {
        MainActor.assumeIsolated {
            let registered: ProductPresenceRegistering? = RootDependencyLocator.getDependency()

            guard registered == nil else { return }

            let coordinator = ProductUpdateCoordinator(
                contentLoader: contentLoader,
                workerReloader: workerReloader,
                noticePresenter: ProductUpdateNoticePresenter(application: .shared, iconFactory: iconFactory),
                activity: ApplicationActivity(),
                privilegedProducts: PrivilegedProductsProvider(tldProvider: DotNsTldProviderFacade.shared),
                logger: logger,
                privilegedProductsDiagnostic: ThresholdIssueDiagnostic(
                    flow: "productUpdate",
                    kind: "privilegedProductsUnavailable",
                    reporter: IssueReportingFacade.shared
                )
            )

            RootDependencyLocator.setDependency(coordinator as ProductPresenceRegistering)
            coordinator.start()
        }
    }
}
