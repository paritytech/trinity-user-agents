import Foundation

@MainActor
protocol WalletQRScanDelegate: AnyObject {
    func walletQRScanDidReceiveURL(_ url: URL)
}
