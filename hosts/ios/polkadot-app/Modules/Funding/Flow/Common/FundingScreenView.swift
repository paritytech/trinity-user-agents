import DesignSystem
import SwiftUI
import UIKit

/// Hosts one funding screen's SwiftUI view on the funding sheet's colours,
/// under the sheet's navigation bar. Each screen's controller draws the view
/// for every view model its presenter pushes; there is none before the
/// presenter's setup, which runs as the view loads and pushes the first.
/// The bar's back button runs `onBack`, so leaving a screen goes through its
/// presenter.
class FundingScreenController<Content: View>: UIHostingController<Content?>, FundingFlowScreenTagged {
    let screen: FundingFlowScreen
    private let onLoad: () -> Void

    init(screen: FundingFlowScreen, onLoad: @escaping () -> Void, onBack: (() -> Void)? = nil) {
        self.screen = screen
        self.onLoad = onLoad
        super.init(rootView: nil)
        if let onBack {
            navigationItem.backAction = UIAction { _ in onBack() }
        }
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

extension View {
    /// Lays a screen out on the funding sheet.
    func fundingScreen() -> some View {
        padding(DSSpacings.mediumIncreased)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background(Color.bgSurfaceContainer.ignoresSafeArea())
    }
}
