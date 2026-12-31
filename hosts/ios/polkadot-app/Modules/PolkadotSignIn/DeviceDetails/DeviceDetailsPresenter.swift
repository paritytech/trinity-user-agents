import Foundation
import PolkadotUI
import TrUAPIHost

@MainActor
final class DeviceDetailsPresenter {
    weak var view: DeviceDetailsViewProtocol?

    private let wireframe: DeviceDetailsWireframeProtocol
    private let viewModelFactory: DeviceDetailsViewModelMaking
    private let host: PairedHost

    init(
        wireframe: DeviceDetailsWireframeProtocol,
        viewModelFactory: DeviceDetailsViewModelMaking,
        host: PairedHost
    ) {
        self.wireframe = wireframe
        self.viewModelFactory = viewModelFactory
        self.host = host
    }
}

extension DeviceDetailsPresenter: DeviceDetailsPresenterProtocol {
    func setup() {
        let viewModel = viewModelFactory.makeViewModel(from: host)
        view?.didReceive(viewModel: viewModel)
    }

    func removeDevice() {
        wireframe.showRemoveDevice(
            from: view,
            host: host
        ) { [weak self] success in
            guard let self else { return }

            if success {
                wireframe.close(from: view)
            } else {
                view?.controller.showToast(
                    message: String(localized: .linkedDevicesSignInError),
                    type: .error
                )
            }
        }
    }
}
