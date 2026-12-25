import UIKit
import UIKitExt

@MainActor
protocol WalletQRScanPresentable {
    func showWalletQRScan(from view: ControllerBackedProtocol?, delegate: WalletQRScanDelegate)
}

@MainActor
extension WalletQRScanPresentable {
    func showWalletQRScan(from view: ControllerBackedProtocol?, delegate: WalletQRScanDelegate) {
        guard let scanView = WalletQRScanViewFactory.createView(for: delegate) else {
            return
        }

        let navigationController = AppNavigationController.scanner(root: scanView.controller)
        view?.controller.present(navigationController, animated: true)
    }

    func showWalletQRScan(from view: ControllerBackedProtocol?, resultHandler: WalletQRScanResultHandler) {
        resultHandler.view = view
        showWalletQRScan(from: view, delegate: resultHandler)
    }
}
