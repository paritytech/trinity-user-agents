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

private final class NetworksPopoverController: UIHostingController<NetworksPopoverContentView>,
    UIPopoverPresentationControllerDelegate {
    private weak var statusButton: TopBarStatusButton?

    init(viewModel: ConnectionStatusSheetViewModel, statusButton: TopBarStatusButton) {
        self.statusButton = statusButton
        super.init(rootView: NetworksPopoverContentView(viewModel: viewModel))

        sizingOptions = .preferredContentSize
        modalPresentationStyle = .popover
        popoverPresentationController?.sourceItem = statusButton
        popoverPresentationController?.permittedArrowDirections = .up
        popoverPresentationController?.delegate = self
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
