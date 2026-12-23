import Foundation

@MainActor
enum DeviceTransferSenderViewFactory {
    static func createView(
        request: DeviceTransferRequest,
        observer: RootStateObserving
    ) -> DeviceTransferSenderViewProtocol {
        let issueDiagnostics = DeviceTransferIssueDiagnostics.makeDefault()
        let statusStore = InstallationStatusStore(logger: Logger.shared)
        let interactor = DeviceTransferSenderInteractor(
            coreFactory: DeviceTransferCoreFactory(statusStore: statusStore, logger: Logger.shared),
            servicesFactory: DeviceTransferServicesFactory(
                statusStore: statusStore,
                logger: Logger.shared,
                issueDiagnostics: issueDiagnostics
            ),
            dashboardServices: DashboardServices.manager,
            screenSleep: OperatingSystemMediator(),
            settings: DeviceTransferSenderModuleSettings(setupDiagnostic: issueDiagnostics.setupFailed),
            logger: Logger.shared
        )
        let wireframe = DeviceTransferSenderWireframe(observer: observer)
        let presenter = DeviceTransferSenderPresenter(request: request, interactor: interactor, wireframe: wireframe)
        let view = DeviceTransferSenderViewController(presenter: presenter)

        presenter.view = view
        interactor.presenter = presenter

        return view
    }
}
