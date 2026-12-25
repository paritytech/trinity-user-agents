import PolkadotUI
import SwiftUI
import UIKit

final class DebugFeatureFlagsViewController: UIHostingController<SettingsViewLayout> {
    let presenter: DebugFeatureFlagsPresenterProtocol

    init(presenter: DebugFeatureFlagsPresenterProtocol) {
        self.presenter = presenter
        super.init(rootView: SettingsViewLayout(sections: [], appVersion: nil))
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        view.backgroundColor = .bgSurfaceMain
        title = "Remote Config"

        let search = UISearchController(searchResultsController: nil)
        search.searchResultsUpdater = self
        search.obscuresBackgroundDuringPresentation = false
        search.searchBar.placeholder = String(localized: "Search keys")
        search.searchBar.autocapitalizationType = .none
        search.searchBar.autocorrectionType = .no
        navigationItem.searchController = search
        navigationItem.preferredSearchBarPlacement = .stacked
        navigationItem.hidesSearchBarWhenScrolling = false
        definesPresentationContext = true

        presenter.setup()
    }
}

extension DebugFeatureFlagsViewController: UISearchResultsUpdating {
    func updateSearchResults(for searchController: UISearchController) {
        presenter.search(searchController.searchBar.text ?? "")
    }
}

extension DebugFeatureFlagsViewController: DebugFeatureFlagsViewProtocol {
    func applyContent(_ sections: [SettingsViewLayout.Section]) {
        rootView = SettingsViewLayout(sections: sections, appVersion: nil)
    }
}
