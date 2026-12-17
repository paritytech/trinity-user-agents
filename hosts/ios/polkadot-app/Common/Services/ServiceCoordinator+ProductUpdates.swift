import struct TrUAPIHost.ProductId
import Foundation
import FoundationExt
import Keystore_iOS
import Products

extension ServiceCoordinator {
    static func registerProductUpdates(
        contentLoader: ProductContentLoading,
        iconFactory: ProductIconViewModelMaking,
        logger: LoggerProtocol
    ) {
        MainActor.assumeIsolated {
            let registered: ProductPresenceRegistering? = RootDependencyLocator.getDependency()

            guard registered == nil else { return }

            let coordinator = ProductUpdateCoordinator(
                contentLoader: contentLoader,
                workerReloader: CurrentSessionWorkerReloader(),
                noticePresenter: ProductUpdateNoticePresenter(application: .shared, iconFactory: iconFactory),
                refreshSources: ProductUpdateCoordinator.RefreshSources(
                    applicationStateStreams: ApplicationStateStreamFactory(),
                    hostPlacedProducts: HostPlacedProductsProvider(
                        settingsManager: SettingsManager.shared,
                        tldProvider: DotNsTldProviderFacade.shared
                    )
                ),
                logger: logger
            )

            RootDependencyLocator.setDependency(coordinator as ProductPresenceRegistering)
            coordinator.start()
        }
    }
}

struct CurrentSessionWorkerReloader: ProductWorkerReloading {
    private let currentSession: () -> ProductWorkerReloading?

    init(currentSession: @escaping () -> ProductWorkerReloading? = {
        RootDependencyLocator.getDependency() as TrUAPIHostRuntimeProviding?
    }) {
        self.currentSession = currentSession
    }

    func reloadWorker(of productId: ProductId) {
        currentSession()?.reloadWorker(of: productId)
    }
}
