import PolkadotUI
import SwiftUI
import UIKit

@MainActor
enum NetworksPopoverViewFactory {
    static func createView(
        viewModel: ConnectionStatusSheetViewModel,
        statusButton: TopBarStatusButton
    ) -> UIViewController {
        NetworksPopoverController(viewModel: viewModel, statusButton: statusButton)
    }
}

/// A popover that looks like the system menus of the Top bar: under its button with no arrow, and light or dark with
/// the bar.
private final class NetworksPopoverController: UIHostingController<NetworksPopoverContentView>,
    UIPopoverPresentationControllerDelegate {
    private weak var statusButton: TopBarStatusButton?

    override var preferredContentSize: CGSize {
        didSet { placeUnderButton() }
    }

    init(viewModel: ConnectionStatusSheetViewModel, statusButton: TopBarStatusButton) {
        self.statusButton = statusButton
        super.init(rootView: NetworksPopoverContentView(viewModel: viewModel))

        sizingOptions = .preferredContentSize
        modalPresentationStyle = .popover
        popoverPresentationController?.sourceView = statusButton
        popoverPresentationController?.permittedArrowDirections = []
        popoverPresentationController?.popoverLayoutMargins = .zero
        popoverPresentationController?.delegate = self

        let barStyle = statusButton.traitCollection.userInterfaceStyle
        overrideUserInterfaceStyle = barStyle
        popoverPresentationController?.traitOverrides.userInterfaceStyle = barStyle

        preferredContentSize = Self.contentSize(for: viewModel)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        view.backgroundColor = .clear
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)

        statusButton?.showsDetails = true
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)

        statusButton?.showsDetails = false
    }

    /// Keeps the popover from turning into a sheet on iPhone.
    func adaptivePresentationStyle(
        for _: UIPresentationController,
        traitCollection _: UITraitCollection
    ) -> UIModalPresentationStyle {
        .none
    }
}

private extension NetworksPopoverController {
    /// `sizingOptions` gives a size only after the first layout. Until then UIKit would stretch the popover over the
    /// screen, so it needs a size before it is presented.
    static func contentSize(for viewModel: ConnectionStatusSheetViewModel) -> CGSize {
        let content = UIHostingController(rootView: NetworksPopoverView(summary: NetworksSummary(rows: viewModel.rows)))
        return content.sizeThatFits(in: UIView.layoutFittingExpandedSize)
    }

    /// Puts the popover 6 pt under the bar, which ends 2 pt below its button. Before iOS 26 UIKit draws the popover
    /// higher than its source rect asks, so the gap makes up for it.
    static var buttonGap: CGFloat {
        if #available(iOS 26.0, *) {
            return 8
        }

        return 14
    }

    /// Without an arrow the popover is centred on its source rect, so the rect's centre moves with the size.
    func placeUnderButton() {
        guard let statusButton, preferredContentSize != .zero else {
            return
        }

        let bounds = statusButton.bounds
        let center = CGPoint(
            x: bounds.maxX - preferredContentSize.width / 2,
            y: bounds.maxY + Self.buttonGap + preferredContentSize.height / 2
        )
        popoverPresentationController?.sourceRect = CGRect(origin: center, size: CGSize(width: 1, height: 1))
        popoverPresentationController?.containerView?.setNeedsLayout()
    }
}

/// Reads `rows` inside `body` so observation tracks it and the open popover updates.
private struct NetworksPopoverContentView: View {
    let viewModel: ConnectionStatusSheetViewModel

    var body: some View {
        ScrollView {
            NetworksPopoverView(summary: NetworksSummary(rows: viewModel.rows))
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}
