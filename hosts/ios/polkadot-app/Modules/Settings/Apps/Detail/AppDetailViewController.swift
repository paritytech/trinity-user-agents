import UIKit
import SwiftUI
import PolkadotUI

final class AppDetailViewController: UIHostingController<AppDetailViewLayout> {
    let presenter: AppDetailPresenterProtocol

    var onTopBarItemChanged: (() -> Void)?

    init(presenter: AppDetailPresenterProtocol) {
        self.presenter = presenter
        super.init(rootView: AppDetailViewLayout())
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        view.backgroundColor = .bgSurfaceMain

        rootView.viewModel.onPermissionsTap = { [weak self] in
            self?.presenter.didTapPermissions()
        }

        presenter.setup()
    }
}

extension AppDetailViewController: AppDetailViewProtocol {
    func didReceive(name: String, subtitle: String?) {
        rootView.viewModel.name = name
        rootView.viewModel.subtitle = subtitle
        title = name
        onTopBarItemChanged?()
    }

    func didReceive(avatar: AvatarViewModel) {
        rootView.viewModel.avatar = avatar
    }

    func didReceive(icon: AnyImageViewModel) {
        rootView.viewModel.icon = icon
    }
}

// MARK: - TopBarItemProviding

/// The app's name arrives after the screen opens, and the bar does not follow a later change of a plain title.
extension AppDetailViewController: TopBarItemProviding {
    var topBarItem: TopBarItem {
        TopBarItem(title: title ?? "", back: topBarBack)
    }
}
