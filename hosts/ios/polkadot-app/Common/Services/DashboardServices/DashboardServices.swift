import Foundation
import FoundationExt

protocol DashboardServicesResetting: AnyObject {
    @MainActor func reset()
}

extension DashboardServicesManager: DashboardServicesResetting {}

enum DashboardServices {
    static let flowStateProvider: SPAFlowStateProviding = SPAFlowStateProvider()

    @MainActor static let manager = DashboardServicesManager<ServiceCoordinator>(
        background: DashboardServicesBackground(
            bootstrapper: BackgroundTaskBootstrapper.makeDefault(),
            deadline: .seconds(20)
        ),
        coordinatorFactory: ServiceCoordinatorFactory(
            flowStateProvider: flowStateProvider,
            stackNotices: StackNoticeModuleFactory.createModule()
        ),
        connectionRetention: ChainRegistryConnectionRetention(),
        activity: ApplicationActivity(),
        logger: Logger.shared
    )
}

struct ServiceCoordinatorFactory: DashboardServicesCoordinatorMaking {
    let flowStateProvider: SPAFlowStateProviding
    /// Outlives each coordinator, as the core's tracker asks, so a runtime built again does not bring back a notice
    /// the user closed.
    let stackNotices: StackNoticeModule

    @MainActor
    func makeCoordinator() -> ServiceCoordinator? {
        ServiceCoordinator.createDefault(spaFlowState: flowStateProvider.flowState(), stackNotices: stackNotices)
    }
}
