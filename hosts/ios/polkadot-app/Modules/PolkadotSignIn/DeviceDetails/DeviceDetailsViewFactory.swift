import Foundation
import TrUAPIHost

@MainActor
enum DeviceDetailsViewFactory {
    static func createView(
        host: PairedHost,
        serviceCoordinator: ServiceCoordinatorProtocol
    ) -> DeviceDetailsViewProtocol? {
        let wireframe = DeviceDetailsWireframe(serviceCoordinator: serviceCoordinator)

        let presenter = DeviceDetailsPresenter(
            wireframe: wireframe,
            viewModelFactory: DeviceDetailsViewModelFactory(),
            host: host
        )

        let view = DeviceDetailsViewController(presenter: presenter)

        presenter.view = view

        return view
    }
}
