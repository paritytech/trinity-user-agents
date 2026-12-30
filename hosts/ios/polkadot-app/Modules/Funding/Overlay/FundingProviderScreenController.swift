import DesignSystem
import PolkadotUI
import SwiftUI
import TrUAPIHost
import UIKit

/// A provider's own screen, full screen over the app, for as long as the
/// provider needs it.
///
/// The session is already running, so leaving the screen only hides it. A
/// provider takes a screen that answers before the user acted on it as the user
/// giving up, so a hidden screen stays unanswered and the CASH card can show it
/// again. It answers `Closed` when the user says they sent the transfer the
/// session waits on, or when the core closes it once the payment moved, and
/// `Dismissed` only when it could not be shown at all.
final class FundingProviderScreenController: UIViewController {
    let providerId: ProductId
    private let page: UIViewController
    private let showsSentFunds: Bool
    private var completion: ((FundingFrameOutcome) -> Void)?

    init(
        providerId: ProductId,
        page: UIViewController,
        showsSentFunds: Bool,
        completion: @escaping (FundingFrameOutcome) -> Void
    ) {
        self.providerId = providerId
        self.page = page
        self.showsSentFunds = showsSentFunds
        self.completion = completion
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .fullScreen
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .bgSurfaceMain

        let topBar = hosted(FundingProviderScreenTopBar { [weak self] in self?.hide() })
        embed(page)
        embed(topBar)

        var constraints = [
            topBar.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            topBar.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            topBar.view.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            topBar.view.heightAnchor.constraint(equalToConstant: Self.topBarHeight),
            page.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            page.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            page.view.topAnchor.constraint(equalTo: topBar.view.bottomAnchor)
        ]

        if showsSentFunds {
            let bottomBar = hosted(FundingProviderScreenSentFundsBar { [weak self] in self?.finish(.closed) })
            embed(bottomBar)
            constraints += [
                bottomBar.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
                bottomBar.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
                bottomBar.view.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
                bottomBar.view.heightAnchor.constraint(equalToConstant: Self.bottomBarHeight),
                page.view.bottomAnchor.constraint(equalTo: bottomBar.view.topAnchor)
            ]
        } else {
            constraints.append(page.view.bottomAnchor.constraint(equalTo: view.bottomAnchor))
        }

        NSLayoutConstraint.activate(constraints)
    }

    /// Hides the screen without answering the core.
    func hide() {
        guard presentingViewController != nil, !isBeingDismissed else { return }
        dismiss(animated: true)
    }

    /// Answers the core once and takes the screen down, then runs `dismissed`.
    func finish(_ outcome: FundingFrameOutcome, dismissed: (() -> Void)? = nil) {
        guard let completion else { return }
        self.completion = nil

        if presentingViewController != nil {
            dismiss(animated: true, completion: dismissed)
        } else {
            dismissed?()
        }
        completion(outcome)
    }
}

private extension FundingProviderScreenController {
    static let topBarHeight: CGFloat = 56
    static let bottomBarHeight: CGFloat = 76

    func embed(_ child: UIViewController) {
        addChild(child)
        child.view.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(child.view)
        child.didMove(toParent: self)
    }

    func hosted(_ content: some View) -> UIViewController {
        let host = UIHostingController(rootView: content)
        host.view.backgroundColor = .clear
        return host
    }
}

private struct FundingProviderScreenTopBar: View {
    let onBack: () -> Void

    var body: some View {
        HStack {
            Button(action: onBack) {
                Image(systemName: "chevron.left")
                    .font(.system(size: 16, weight: .semibold))
            }
            .buttonStyle(.dsIcon(style: .secondary, shape: .pill, size: .medium))
            Spacer()
        }
        .padding(.horizontal, DSSpacings.medium)
        .frame(maxHeight: .infinity)
    }
}

/// A bank transfer happens outside the app, so the user says when it is done.
private struct FundingProviderScreenSentFundsBar: View {
    let onSentFunds: () -> Void

    var body: some View {
        DSButton(.Funding.screenSentFunds, expands: true, action: onSentFunds)
            .padding(.horizontal, DSSpacings.mediumIncreased)
            .frame(maxHeight: .infinity)
    }
}
