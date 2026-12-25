import DesignSystem
import PolkadotUI
import SwiftUI
import UIKit

/// Hosts one funding screen's SwiftUI view on the funding sheet's colours,
/// under the sheet's Top bar. Each screen's controller draws the view
/// for every view model its presenter pushes; there is none before the
/// presenter's setup, which runs as the view loads and pushes the first.
/// The bar's Back runs `onBack`, so leaving a screen goes through its
/// presenter.
class FundingScreenController<Content: View>: UIHostingController<Content?>, FundingFlowScreenTagged,
    TopBarItemProviding {
    let screen: FundingFlowScreen
    var onTopBarItemChanged: (() -> Void)?
    var topBarTitle: String {
        didSet {
            guard topBarTitle != oldValue else { return }
            onTopBarItemChanged?()
        }
    }

    private let onLoad: () -> Void
    private let onBack: (() -> Void)?

    var topBarButtons: [TopBarItem.Button] { [] }

    var topBarItem: TopBarItem {
        // The first view model, which can name the screen, comes as the view loads.
        loadViewIfNeeded()
        return TopBarItem(title: topBarTitle, back: onBack.map(makeBack) ?? topBarBack, buttons: topBarButtons)
    }

    init(
        screen: FundingFlowScreen,
        title: String = "",
        onLoad: @escaping () -> Void,
        onBack: (() -> Void)? = nil
    ) {
        self.screen = screen
        topBarTitle = title
        self.onLoad = onLoad
        self.onBack = onBack
        super.init(rootView: nil)
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .bgSurfaceContainer
        onLoad()
    }
}

private extension FundingScreenController {
    func makeBack(running onBack: @escaping () -> Void) -> TopBarItem.Back {
        TopBarItem.Back(accessibilityLabel: String(localized: .Common.back)) { [weak self] in
            guard
                let self,
                let navigationController,
                navigationController.transitionCoordinator == nil,
                navigationController.topViewController === self
            else {
                return
            }
            onBack()
        }
    }
}

extension TopBarItem.Button {
    /// Opens the funding history. The dot says that a payment is still running.
    static func fundingHistory(isRunning: Bool = false, action: @escaping () -> Void) -> TopBarItem.Button {
        TopBarItem.Button(
            image: UIImage(systemName: "clock.arrow.circlepath") ?? UIImage(),
            accessibilityLabel: String(localized: .Funding.historyTitle),
            dotAccessibilityValue: isRunning ? String(localized: .Common.inProgress) : nil,
            action: action
        )
    }
}

extension View {
    /// Lays a screen out on the funding sheet.
    func fundingScreen() -> some View {
        padding(DSSpacings.mediumIncreased)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background(Color.bgSurfaceContainer.ignoresSafeArea())
    }
}
