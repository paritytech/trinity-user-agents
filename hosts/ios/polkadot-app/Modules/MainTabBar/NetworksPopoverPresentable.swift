import PolkadotUI
import UIKit
import UIKitExt

/// A screen with a Top bar of its own, whose Status button the networks popover points at.
@MainActor
protocol StatusButtonOwning: AnyObject {
    var statusButton: TopBarStatusButton { get }
}

@MainActor
protocol NetworksPopoverPresentable {
    func showNetworks(_ viewModel: ConnectionStatusSheetViewModel, from view: ControllerBackedProtocol?)
}

extension NetworksPopoverPresentable {
    func showNetworks(_ viewModel: ConnectionStatusSheetViewModel, from view: ControllerBackedProtocol?) {
        guard
            let controller = view?.controller,
            let statusButton = (view as? StatusButtonOwning)?.statusButton,
            controller.presentedViewController == nil
        else {
            return
        }

        let popover = NetworksPopoverViewFactory.createView(viewModel: viewModel, statusButton: statusButton)
        controller.present(popover, animated: true)
    }
}
