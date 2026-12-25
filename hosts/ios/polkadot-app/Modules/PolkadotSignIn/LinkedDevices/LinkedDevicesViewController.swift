import UIKit
import PolkadotUI
import FoundationExt

final class LinkedDevicesViewController: UIViewController, ViewHolder {
    typealias RootViewType = LinkedDevicesViewLayout

    let presenter: LinkedDevicesPresenterProtocol

    var onTopBarItemChanged: (() -> Void)?
    private var hasDevices = false

    init(presenter: LinkedDevicesPresenterProtocol) {
        self.presenter = presenter
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func loadView() {
        view = LinkedDevicesViewLayout()
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        setupHandlers()
        presenter.setup()
    }
}

extension LinkedDevicesViewController: LinkedDevicesViewProtocol {
    func didReceive(viewModel: LinkedDevicesViewLayout.ViewModel) {
        rootView.bind(viewModel: viewModel)
        hasDevices = if case .devices = viewModel { true } else { false }
        onTopBarItemChanged?()
    }
}

// MARK: - TopBarItemProviding

extension LinkedDevicesViewController: TopBarItemProviding {
    var topBarItem: TopBarItem {
        let addButton = TopBarItem.Button(
            image: .linkedDevicesAdd,
            accessibilityLabel: String(localized: .linkedDevicesEmptyTitle)
        ) { [weak self] in
            self?.presenter.scanQRCode()
        }
        return TopBarItem(
            title: String(localized: .linkedDevicesTitle),
            back: topBarBack,
            buttons: hasDevices ? [addButton] : []
        )
    }
}

private extension LinkedDevicesViewController {
    func setupHandlers() {
        rootView.bind(scanAction: { [weak self] in
            self?.presenter.scanQRCode()
        })

        rootView.bind(howItWorksAction: { [weak self] in
            self?.presenter.howItWorks()
        })

        rootView.bind(deviceSelectedAction: { [weak self] index in
            self?.presenter.selectDevice(at: index)
        })
    }
}
