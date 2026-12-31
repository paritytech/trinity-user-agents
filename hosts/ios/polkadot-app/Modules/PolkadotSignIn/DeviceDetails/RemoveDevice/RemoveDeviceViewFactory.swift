import Foundation
import TrUAPIHost

@MainActor
enum RemoveDeviceViewFactory {
    static func createView(
        host: PairedHost,
        serviceCoordinator: ServiceCoordinatorProtocol,
        onResult: @escaping (Bool) -> Void
    ) -> RemoveDeviceViewProtocol? {
        let wireframe = RemoveDeviceWireframe()

        let interactor = RemoveDeviceInteractor(pairedHosts: serviceCoordinator.pairedHosts)

        let presenter = RemoveDevicePresenter(
            interactor: interactor,
            wireframe: wireframe,
            host: host,
            onResult: onResult
        )

        let view = RemoveDeviceViewController(presenter: presenter)
        interactor.presenter = presenter
        presenter.view = view

        BottomSheetViewFacade.setupBottomSheet(from: view, preferredHeight: nil)

        return view
    }
}
