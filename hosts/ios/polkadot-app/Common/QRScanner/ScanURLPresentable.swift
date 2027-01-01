import UIKit
import UIKitExt

@MainActor
protocol ScanURLPresentable {
    func showURLScan(
        from view: ControllerBackedProtocol?,
        delegate: URLScanDelegate,
        initialMessage: String?
    )
}

extension ScanURLPresentable {
    func showURLScan(
        from view: ControllerBackedProtocol?,
        delegate: URLScanDelegate,
        initialMessage: String? = nil
    ) {
        guard let scanView = URLScanViewFactory.createView(
            for: delegate,
            initialMessage: initialMessage
        ) else {
            return
        }

        let navigationController = AppNavigationController.scanner(root: scanView.controller)
        navigationController.modalPresentationStyle = .fullScreen

        view?.controller.present(navigationController, animated: true)
    }
}
