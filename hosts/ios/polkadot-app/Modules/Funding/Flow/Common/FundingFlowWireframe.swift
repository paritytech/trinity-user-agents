import Foundation
import SubstrateSdk
import TrUAPIHost
import UIKit
import UIKitExt

/// What a funding flow needs from the app around it.
@MainActor
protocol FundingFlowEnvironment: AnyObject {
    /// The payment balance's asset, as the app draws the digital dollar
    /// figure.
    var cashInfo: AssetBalanceDisplayInfo { get }
    /// The payment balance's symbol, set after its figure.
    var cashSymbol: String { get }
    var branding: FundingProviderBranding { get }
    /// Reads network and token icons from the providers' archives; nil
    /// when the app cannot, and the marks keep their monogram.
    var iconLoader: FundingIconLoader? { get }
    /// Calls `onChange` with what a payment can spend, now and on every
    /// balance change, until the calling task is cancelled. Returns without
    /// calling it when the balance cannot be followed.
    func followSpendable(_ onChange: @escaping @MainActor (Balance) -> Void) async
}

/// Moves between one funding flow's screens, on the sheet the flow is shown
/// in. Every screen's wireframe protocol is answered here, since they all
/// move on the same sheet.
@MainActor
final class FundingFlowWireframe {
    let flowState: FundingFlowState
    let service: FundingServiceProtocol
    let environment: FundingFlowEnvironment
    let viewModelFactory: FundingViewModelFactoryProtocol
    private(set) weak var navigation: AppNavigationController?

    init(
        flowState: FundingFlowState,
        service: FundingServiceProtocol,
        environment: FundingFlowEnvironment,
        viewModelFactory: FundingViewModelFactoryProtocol
    ) {
        self.flowState = flowState
        self.service = service
        self.environment = environment
        self.viewModelFactory = viewModelFactory
    }

    /// The sheet with `root` at the bottom and `pushed` over it, the last
    /// one showing. Every way back goes through a screen's presenter, so the
    /// back swipes are off.
    func makeSheet(_ root: FundingFlowScreen, pushing pushed: [FundingFlowScreen] = []) -> UIViewController {
        let rootScreen = makeScreen(root)
        let sheet = AppNavigationController.pageSheet(root: rootScreen, background: .bgSurfaceContainer)
        sheet.setViewControllers([rootScreen] + pushed.map(makeScreen), animated: false)
        sheet.setSystemBackSwipesEnabled(false)
        sheet.onDismiss = { [weak self] in self?.didLeave() }
        navigation = sheet
        return sheet
    }

    /// The screens on the sheet now, bottom first.
    var screens: [FundingFlowScreen] {
        navigation?.viewControllers.compactMap { ($0 as? FundingFlowScreenTagged)?.screen } ?? []
    }
}

/// The screens of a funding flow.
enum FundingFlowScreen: Hashable {
    case amount
    case summary
    case fees
    case country
    case providers
    case network
    case token
    case deposit
    case progress
    case cancelConfirm
}

/// A screen's controller says which flow screen it is.
@MainActor
protocol FundingFlowScreenTagged: AnyObject {
    var screen: FundingFlowScreen { get }
}

// MARK: - Moving between screens

extension FundingFlowWireframe {
    func show(_ screen: FundingFlowScreen) {
        navigation?.pushViewController(makeScreen(screen), animated: true)
    }

    func back() {
        guard let navigation, navigation.viewControllers.count > 1 else {
            close()
            return
        }
        navigation.popViewController(animated: true)
    }

    /// The session's progress screen: the one on the sheet, or a new one in
    /// place of every screen when there is none.
    func showProgress() {
        guard let navigation else { return }

        if let progress = navigation.viewControllers
            .last(where: { ($0 as? FundingFlowScreenTagged)?.screen == .progress }) {
            navigation.popToViewController(progress, animated: true)
        } else {
            navigation.setViewControllers([makeScreen(.progress)], animated: true)
        }
    }

    /// Where to send a crypto deposit, over the session's progress, in place
    /// of every screen.
    func showDeposit() {
        navigation?.setViewControllers([makeScreen(.progress), makeScreen(.deposit)], animated: true)
    }

    /// Takes the flow down, then calls `completion`. A session that never
    /// started is dropped.
    func close(then completion: (() -> Void)? = nil) {
        guard let navigation else {
            didLeave()
            completion?()
            return
        }
        navigation.dismissIfPresented { [weak self] in
            self?.didLeave()
            completion?()
        }
    }

    /// The history over the flow, which stays up underneath: closing the
    /// history comes back to the screen it was opened from.
    func showHistory() {
        flowState.onHistory?()
    }

    func startOver() {
        let direction = flowState.direction
        let onStartOver = flowState.onStartOver
        close { onStartOver?(direction) }
    }
}

extension FundingFlowWireframe: FundingToastPresentable {}

private extension FundingFlowWireframe {
    func didLeave() {
        service.leave(flowState.entryId)
        flowState.onClose?()
        flowState.onClose = nil
    }

    func makeScreen(_ screen: FundingFlowScreen) -> UIViewController {
        switch screen {
        case .amount: FundingAmountViewFactory.createView(wireframe: self)
        case .summary: FundingSummaryViewFactory.createView(wireframe: self)
        case .fees: FundingFeesViewFactory.createView(wireframe: self)
        case .country: FundingCountryViewFactory.createView(wireframe: self)
        case .providers: FundingProvidersViewFactory.createView(wireframe: self)
        case .network: FundingNetworkViewFactory.createView(wireframe: self)
        case .token: FundingTokenViewFactory.createView(wireframe: self)
        case .deposit: FundingDepositViewFactory.createView(wireframe: self)
        case .progress: FundingProgressViewFactory.createView(wireframe: self)
        case .cancelConfirm: FundingCancelConfirmViewFactory.createView(wireframe: self)
        }
    }
}
