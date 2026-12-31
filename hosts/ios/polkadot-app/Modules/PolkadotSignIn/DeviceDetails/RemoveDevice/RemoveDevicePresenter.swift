import Foundation
import TrUAPIHost

@MainActor
final class RemoveDevicePresenter {
    weak var view: RemoveDeviceViewProtocol?

    private let interactor: RemoveDeviceInteractorInputProtocol
    private let wireframe: RemoveDeviceWireframeProtocol
    private let host: PairedHost
    private let onResult: (Bool) -> Void

    init(
        interactor: RemoveDeviceInteractorInputProtocol,
        wireframe: RemoveDeviceWireframeProtocol,
        host: PairedHost,
        onResult: @escaping (Bool) -> Void
    ) {
        self.interactor = interactor
        self.wireframe = wireframe
        self.host = host
        self.onResult = onResult
    }
}

extension RemoveDevicePresenter: RemoveDevicePresenterProtocol {
    func setup() {
        let description = "\(host.metadata.displayHostName) (\(host.metadata.displayDeviceName))"
        view?.didReceive(deviceDescription: description)
    }

    func confirm() {
        view?.didReceive(isLoading: true)
        interactor.removeDevice(host.peer)
    }

    func cancel() {
        wireframe.close(view: view, completion: nil)
    }
}

extension RemoveDevicePresenter: RemoveDeviceInteractorOutputProtocol {
    func didRemoveDevice() {
        wireframe.close(view: view) { [onResult] in
            onResult(true)
        }
    }

    func didFailToRemoveDevice(error _: Error) {
        wireframe.close(view: view) { [onResult] in
            onResult(false)
        }
    }
}
