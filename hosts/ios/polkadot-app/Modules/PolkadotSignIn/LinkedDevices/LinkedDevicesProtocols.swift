import Foundation
import PolkadotUI
import TrUAPIHost
import UIKitExt

protocol LinkedDevicesViewProtocol: ControllerBackedProtocol {
    func didReceive(viewModel: LinkedDevicesViewLayout.ViewModel)
}

@MainActor
protocol LinkedDevicesPresenterProtocol: AnyObject {
    func setup()
    func selectDevice(at index: Int)
    func scanQRCode()
    func howItWorks()
}

protocol LinkedDevicesInteractorInputProtocol: AnyObject {
    func setup()
}

@MainActor
protocol LinkedDevicesInteractorOutputProtocol: AnyObject {
    func didReceiveHosts(_ hosts: [PairedHost])
}

@MainActor
protocol LinkedDevicesWireframeProtocol: AlertPresentable, ErrorPresentable, ScanURLPresentable {
    func showDeviceDetails(from view: LinkedDevicesViewProtocol?, host: PairedHost)
    func completeOpeningURL(from view: LinkedDevicesViewProtocol?, url: URL)
}
