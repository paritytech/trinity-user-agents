import Foundation
import FoundationExt

protocol DashboardServicesResetting: AnyObject {
    @MainActor func reset()
}

extension DashboardServicesManager: DashboardServicesResetting {}

enum DashboardServices {
    static let flowStateProvider: SPAFlowStateProviding = SPAFlowStateProvider()

    @MainActor static let coreModuleProvider = CoreModuleProvider(
        flowStateProvider: flowStateProvider,
        logger: Logger.shared
    )

    @MainActor static let manager = DashboardServicesManager<ServiceCoordinator>(
        background: DashboardServicesBackground(
            bootstrapper: BackgroundTaskBootstrapper.makeDefault(),
            deadline: .seconds(20)
        ),
        coordinatorFactory: ServiceCoordinatorFactory(
            flowStateProvider: flowStateProvider,
            coreModuleProvider: coreModuleProvider
        ),
        connectionRetention: ChainRegistryConnectionRetention(),
        activity: ApplicationActivity(),
        logger: Logger.shared
    )
}

struct ServiceCoordinatorFactory: DashboardServicesCoordinatorMaking {
    let flowStateProvider: SPAFlowStateProviding
    let coreModuleProvider: CoreModuleProviding

    @MainActor
    func makeCoordinator() -> ServiceCoordinator? {
        guard let core = coreModuleProvider.coreModule() else { return nil }

        return ServiceCoordinator.createDefault(
            spaFlowState: flowStateProvider.flowState(),
            core: core
        )
    }
}
