import PolkadotUI
import SnapKit
import SwiftUI
import UIKit

/// Hosts the chain rings at their own size as the accessory of a Top bar.
final class ChainStatusRingsHostingController: UIHostingController<ChainStatusRingsView> {
    init() {
        super.init(rootView: ChainStatusRingsView(models: []))
        sizingOptions = .intrinsicContentSize
        // The rings lie in the screen's own top safe area, which would push them out of place.
        safeAreaRegions = []
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        view.backgroundColor = .clear
        view.snp.makeConstraints { make in
            // A tip does not show on an empty anchor, and the rings have no size until the first statuses arrive.
            make.width.height.greaterThanOrEqualTo(1)
        }
    }

    func install(in topBar: TopBarView, of parent: UIViewController) {
        parent.addChild(self)
        topBar.accessoryView = view
        didMove(toParent: parent)
    }

    func show(_ models: [ChainConnectionStatusViewModel]) {
        rootView = ChainStatusRingsView(models: models)
    }
}
