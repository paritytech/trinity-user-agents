import UIKit
import PolkadotUI
import TrUAPIHost

@MainActor
final class DeviceDetailsWireframe: DeviceDetailsWireframeProtocol {
    private let serviceCoordinator: ServiceCoordinatorProtocol

    init(serviceCoordinator: ServiceCoordinatorProtocol) {
        self.serviceCoordinator = serviceCoordinator
    }

    func showRemoveDevice(
        from view: DeviceDetailsViewProtocol?,
        host: PairedHost,
        onResult: @escaping (Bool) -> Void
    ) {
        guard let removeView = RemoveDeviceViewFactory.createView(
            host: host,
            serviceCoordinator: serviceCoordinator,
            onResult: onResult
        ) else {
            return
        }

        view?.controller.present(removeView.controller, animated: true)
    }

    func close(from view: DeviceDetailsViewProtocol?) {
        view?.controller.navigationController?.popViewController(animated: true)
    }
}
