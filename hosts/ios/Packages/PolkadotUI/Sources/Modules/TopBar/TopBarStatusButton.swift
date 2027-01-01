import SwiftUI
import UIKit

internal import SnapKit

/// The last control of the Top bar. It shows at a glance how the networks are doing.
public final class TopBarStatusButton: TopBarButton {
    /// Keeps the button bright while the details it opened are on screen.
    public var showsDetails: Bool {
        get { glassView.isLit }
        set { glassView.isLit = newValue }
    }

    private let indicatorController = UIHostingController(
        rootView: NetworksIndicatorView(summary: NetworksSummary(rows: []))
    )

    override public init(frame: CGRect) {
        super.init(frame: frame)
        setupIndicator()

        let title = String(localized: .Common.networksTitle)
        accessibilityLabel = title
        largeContentTitle = title
    }

    @available(*, unavailable)
    public required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    public func bind(_ summary: NetworksSummary) {
        indicatorController.rootView = NetworksIndicatorView(summary: summary)
        accessibilityValue = summary.accessibilityValue
    }
}

private extension TopBarStatusButton {
    func setupIndicator() {
        // A screen may count the bar into its own top safe area, which would push the indicator out of place.
        indicatorController.safeAreaRegions = []

        snp.makeConstraints { make in
            make.width.equalTo(Self.height)
        }

        guard let indicatorView = indicatorController.view else {
            return
        }
        indicatorView.backgroundColor = .clear
        indicatorView.isUserInteractionEnabled = false
        glassView.contentView.addSubview(indicatorView)
        indicatorView.snp.makeConstraints { make in
            make.center.equalToSuperview()
            make.size.equalTo(NetworksIndicatorView.diameter)
        }
    }
}
