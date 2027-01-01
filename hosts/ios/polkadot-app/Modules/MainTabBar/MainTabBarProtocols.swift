import struct TrUAPIHost.ProductId
import UIKit
import PolkadotUI
import UIKitExt
import ExternalAccessibility
import Products

protocol MainTabBarViewProtocol: ControllerBackedProtocol, AppWidgetManaging {
    func show(slots: [TabBarSlot], selecting tab: TabBarItem)
    func select(tab: TabBarItem)
    func setLabels(visible: Bool)
    func setAlwaysShown(_ isOn: Bool)
    func showSPATabs(_ viewModels: [SPATabChipViewModel])
    func showChainStatus(_ rows: [ChainConnectionStatusViewModel])
    func showProductGamePill(_ viewModel: ProductGamePillViewModel?)
    func showSettingsAttention(_ isVisible: Bool)
}

@MainActor
protocol MainTabBarPresenterProtocol: AnyObject {
    func setup()
    func configureViews()
    func didRequestConnectionStatus()
    func didRequestNetworks()
    func didRequestSettings()
    func didRequestBackupSettings()
    func didFindChat(_ model: ChatOpenModel)
}

protocol MainTabBarInteractorInputProtocol: AnyObject {
    func setup()
    /// Lets the core present the provider's screen `request` asked for.
    func openProviderFrame(_ request: FundingFrameRequest)
}

@MainActor
protocol MainTabBarInteractorOutputProtocol: AnyObject {
    func didReceiveWidget(
        configuration: any HashableContentConfiguration,
        for extensionId: ChatExtension.Id
    )
    func didRemoveWidget(for extensionId: ChatExtension.Id)
    func didReceivePolkadotSignInRequest(with url: URL)
    func didReceiveSPATabs(_ tabs: [SPATab])
    func didReceiveChainStatus(_ rows: [ChainConnectionStatusViewModel])
    func didReceiveTabBarLabelsEnabled(_ isEnabled: Bool)
    func didReceiveTabBarAlwaysShown(_ isOn: Bool)
    func didReceiveProductGamePill(_ pill: ProductGamePill?)
    func didReceivePaymentsSetupWaiting(_ isWaiting: Bool)
    func didReceiveDeviceTransferRequest(_ request: DeviceTransferRequest)
    func didReceiveInstallationStatus(_ status: InstallationStatus)
    func didReceive(fundingEvent: FundingEvent)
    func didReceiveRestoredBalanceWaiting(_ isWaiting: Bool)
}

@MainActor
protocol MainTabBarWireframeProtocol: AnyObject, NetworksPopoverPresentable {
    func showPolkadotSignIn(with url: URL, view: MainTabBarViewProtocol?)
    func showPaymentsSetupNotice(isVisible: Bool)
    func openProduct(productId: ProductId)
    func openChat(_ model: ChatOpenModel)
    func showConnectionStatus(_ viewModel: ConnectionStatusSheetViewModel, from view: MainTabBarViewProtocol?)
    func showSettings(from view: MainTabBarViewProtocol?)
    func showDeviceTransferRequest(_ request: DeviceTransferRequest, from view: MainTabBarViewProtocol?)
    func leaveReplacedInstallation()

    func attachFunding(view: MainTabBarViewProtocol?)
    func presentFunding(_ entry: FundingEntry)
    func presentProviderFrame(_ frame: FundingFrame)
    func closeProviderFrames(entryId: String)
    func showProviderFrameNotice(for request: FundingFrameRequest, onShow: @escaping () -> Void)
    func showProviderNotWorking(_ providerId: ProductId)
    func showBackupSettings(from view: MainTabBarViewProtocol?)
}

enum TabBarItem: String, CaseIterable {
    case chat
    case wallet
    case browse
    case settings

    var image: UIImage {
        let asset: UIImage =
            switch self {
            case .chat: .tabChat
            case .wallet: .tabWallet
            case .browse: .tabBrowse
            case .settings: .tabSettings
            }
        return asset.withRenderingMode(.alwaysTemplate)
    }

    var title: LocalizedStringResource {
        switch self {
        case .chat: .tabChat
        case .wallet: .tabWallet
        case .browse: .tabBrowse
        case .settings: .tabSettings
        }
    }
}

extension TabBarItem {
    func makeBarItem(showsLabel: Bool) -> TabBarBarItem {
        TabBarBarItem(
            icon: image,
            title: showsLabel ? title : nil,
            accessibilityLabel: title,
            accessibilityID: AccessibilityID.Tab.item(for: self)
        )
    }
}

@MainActor
protocol SPAHosting: AnyObject {
    func openProduct(page: ProductPage)
    func presentProduct(page: ProductPage)
    func closeSPA(tabId: UUID)
}
