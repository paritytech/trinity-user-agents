import UIKit
import UIKitExt

// Shared WalletQRScanDelegate implementation: dismisses the scanner, then routes
// scanned URLs into the deeplink pipeline.
final class WalletQRScanResultHandler {
    weak var view: ControllerBackedProtocol?
    /// Closes a scanner that is embedded rather than presented, such as the tab bar's scan panel.
    var closeEmbeddedScanner: (() -> Void)?

    private let schemeNormalizer: DeeplinkSchemeNormalizing

    init(schemeNormalizer: DeeplinkSchemeNormalizing = DeeplinkSchemeNormalizer()) {
        self.schemeNormalizer = schemeNormalizer
    }
}

extension WalletQRScanResultHandler: WalletQRScanDelegate {
    func walletQRScanDidReceiveURL(_ url: URL) {
        let normalizedUrl = schemeNormalizer.normalize(url)
        // Dismiss the scanner first; otherwise the launcher modal stacks on top of it.
        dismissPresented {
            UIApplication.shared.open(normalizedUrl)
        }
    }
}

private extension WalletQRScanResultHandler {
    @MainActor
    func dismissPresented(completion: @escaping () -> Void) {
        guard let presented = view?.controller.presentedViewController else {
            closeEmbeddedScanner?()
            completion()
            return
        }
        presented.dismiss(animated: true, completion: completion)
    }
}
