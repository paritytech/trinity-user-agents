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
        stackStatuses: stackNotices.statuses,
        logger: Logger.shared
    )

    /// Lives as long as the core, which reports each status to it once.
    @MainActor private static let stackNotices = StackNoticeModuleFactory.createModule()

    @MainActor static let manager = DashboardServicesManager<ServiceCoordinator>(
        background: DashboardServicesBackground(
            bootstrapper: BackgroundTaskBootstrapper.makeDefault(),
            deadline: .seconds(20)
        ),
        coordinatorFactory: ServiceCoordinatorFactory(
            flowStateProvider: flowStateProvider,
            stackNotices: stackNotices.presenter,
            coreModuleProvider: coreModuleProvider
        ),
        connectionRetention: ChainRegistryConnectionRetention(),
        activity: ApplicationActivity(),
        logger: Logger.shared
    )
}

struct ServiceCoordinatorFactory: DashboardServicesCoordinatorMaking {
    let flowStateProvider: SPAFlowStateProviding
    let stackNotices: StackNoticePresenter
    let coreModuleProvider: CoreModuleProviding

    @MainActor
    func makeCoordinator() -> ServiceCoordinator? {
        ServiceCoordinator.createDefault(
            spaFlowState: flowStateProvider.flowState(),
            stackNotices: stackNotices,
            core: coreModuleProvider.coreModule()
        )
    }
}
