import PolkadotUI
import TrUAPIHost
import UIKitExt

protocol DeviceDetailsViewProtocol: ControllerBackedProtocol {
    func didReceive(viewModel: DeviceDetailsViewLayout.ViewModel)
}

@MainActor
protocol DeviceDetailsPresenterProtocol: AnyObject {
    func setup()
    func removeDevice()
}

@MainActor
protocol DeviceDetailsWireframeProtocol: AlertPresentable, ErrorPresentable {
    func showRemoveDevice(
        from view: DeviceDetailsViewProtocol?,
        host: PairedHost,
        onResult: @escaping (Bool) -> Void
    )

    func close(from view: DeviceDetailsViewProtocol?)
}
