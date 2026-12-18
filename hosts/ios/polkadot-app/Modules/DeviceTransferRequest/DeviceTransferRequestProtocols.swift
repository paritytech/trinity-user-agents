import PolkadotUI
import UIKitExt

@MainActor
protocol DeviceTransferRequestViewProtocol: ControllerBackedProtocol {
    func didReceive(newPhone: DeviceTransferPhone)
}

@MainActor
protocol DeviceTransferRequestPresenterProtocol: AnyObject {
    func setup()
    func transfer()
    func decline()
}

@MainActor
protocol DeviceTransferRequestInteractorInputProtocol: AnyObject {
    func setup()
    func countPendingActivity()
    func decline(_ request: DeviceTransferRequest)
}

@MainActor
protocol DeviceTransferRequestInteractorOutputProtocol: AnyObject {
    func didReceive(pendingRequest: DeviceTransferRequest?)
    func didReceive(pendingActivity: PendingCoinageActivity)
    func didDecline()
}

@MainActor
protocol DeviceTransferRequestWireframeProtocol: AnyObject {
    func close(from view: DeviceTransferRequestViewProtocol?)
    func closeAsWithdrawn(from view: DeviceTransferRequestViewProtocol?)
    func confirm(_ request: DeviceTransferRequest, from view: DeviceTransferRequestViewProtocol?)
    /// Shows the pending-activity warning over the request sheet; the closures answer the request.
    func warnPendingActivity(
        from view: DeviceTransferRequestViewProtocol?,
        onTransferAnyway: @escaping () -> Void,
        onDecline: @escaping () -> Void
    )
}
