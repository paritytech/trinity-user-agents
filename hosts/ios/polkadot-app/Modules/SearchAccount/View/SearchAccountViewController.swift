import UIKit
import Foundation_iOS
import PolkadotUI
import FoundationExt

final class SearchAccountViewController: UIViewController, ViewHolder {
    typealias RootViewType = SearchAccountViewLayout

    typealias Snapshot = NSDiffableDataSourceSnapshot<
        SearchAccountViewModel.Section,
        Cell
    >
    private typealias DataSource = UITableViewDiffableDataSource<
        SearchAccountViewModel.Section,
        Cell
    >

    enum Cell: Hashable {
        case account(SearchAccountViewModel.ContactRow)
        case recentContact(RecipientViewModel)
        case globalContact(SearchAccountViewModel.AccountType)
        case selfTransfer(isLoading: Bool)

        var accountType: SearchAccountViewModel.AccountType? {
            switch self {
            case let .account(contact): contact.accountType
            case let .recentContact(recentContact): recentContact.accountType
            case let .globalContact(accountType): accountType
            case .selfTransfer: nil
            }
        }

        var isPeerLeft: Bool {
            switch self {
            case let .account(contact): contact.isPeerLeft
            case let .recentContact(recentContact): recentContact.isPeerLeft
            case .globalContact,
                 .selfTransfer:
                false
            }
        }
    }

    // MARK: Properties

    let presenter: SearchAccountPresenterProtocol
    private(set) var viewModel = SearchAccountViewModel()
    private lazy var dataSource = configureDataSource()
    private var statusMessage: String?
    private var isSelfTransferLoading = false
    var onTopBarItemChanged: (() -> Void)?

    // MARK: Initial methods

    init(presenter: SearchAccountPresenterProtocol) {
        self.presenter = presenter
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    // MARK: Life cycle

    override func loadView() {
        view = SearchAccountViewLayout()
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        configureLocalization()
        configureActions()
        configureTableView()
        presenter.viewDidLoad()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)

        setFocusOnSearchBar()
    }

    override func updateContentUnavailableConfiguration(
        using _: UIContentUnavailableConfigurationState
    ) {
        if let statusMessage {
            contentUnavailableConfiguration = UIContentUnavailableConfiguration.titleSubtitle(
                with: statusMessage,
                subtitle: ""
            )
        } else {
            contentUnavailableConfiguration = nil
        }
    }

    // MARK: Private methods

    private func configureLocalization() {
        rootView.addressInputView.titleLabel.text = String(localized: .recipientInputTo)
        rootView.addressInputView.textInputServiceView.applyPasteTitle()

        let placeholder = String(localized: .recipientInputPlaceholder)
        rootView.addressInputView.textField.attributedPlaceholder = NSAttributedString(
            string: placeholder,
            attributes: [
                .foregroundColor: UIColor.textAndIconsPrimaryLight.withAlphaComponent(0.25),
                .font: UIFont.semibold16
            ]
        )
    }

    private func configureActions() {
        let textInputAction = UIAction { [unowned self] _ in
            presenter.searchAccount(rootView.addressInputView.inputValue)
        }
        let editingEndAction = UIAction { [unowned self] _ in
            presenter.didEndEditingInput(rootView.addressInputView.inputValue)
        }
        rootView.addressInputView.textInputServiceView.addAction(textInputAction, for: .editingChanged)
        rootView.addressInputView.textField.addAction(editingEndAction, for: .editingDidEnd)
    }

    private func configureTableView() {
        rootView.tableView.delegate = self
        rootView.tableView.registerClassForCell(SearchAccountTableViewCell.self)
        rootView.tableView.registerClassForCell(SelfTransferTableViewCell.self)
    }

    private func configureDataSource() -> DataSource {
        let dataSource = DataSource(tableView: rootView.tableView) { tableView, _, item in
            let cell: UITableViewCell?

            if case let .selfTransfer(isLoading) = item {
                let selfTransferCell = tableView.dequeueReusableCellWithType(SelfTransferTableViewCell.self)
                selfTransferCell?.bind(isLoading: isLoading)
                cell = selfTransferCell
            } else {
                let accountCell = tableView.dequeueReusableCellWithType(SearchAccountTableViewCell.self)
                accountCell?.bind(cellType: item)
                cell = accountCell
            }

            cell?.backgroundColor = .clear

            return cell
        }
        dataSource.defaultRowAnimation = .fade

        return dataSource
    }

    private func setFocusOnSearchBar() {
        rootView.addressInputView.textField.becomeFirstResponder()
    }

    private func prepareData(_ content: SearchAccountViewModel.Content) -> Snapshot {
        var snapshot = SearchAccountViewController.Snapshot()

        if content.showsSelfTransfer {
            appendSection(.selfTransfer, items: [.selfTransfer(isLoading: isSelfTransferLoading)], to: &snapshot)
        }

        appendSection(.recentContacts, items: content.recent.map { .recentContact($0) }, to: &snapshot)
        appendSection(.contacts, items: content.contacts.map { .account($0) }, to: &snapshot)
        appendSection(.globalSearch, items: content.global.map { .globalContact($0) }, to: &snapshot)

        return snapshot
    }

    private func appendSection(
        _ section: SearchAccountViewModel.Section,
        items: [Cell],
        to snapshot: inout Snapshot
    ) {
        guard !items.isEmpty else { return }

        snapshot.appendSections([section])
        snapshot.appendItems(items)
    }

    private func applySnapshot(_ snapshot: Snapshot) {
        dataSource.apply(snapshot)
    }
}

// MARK: - SearchAccountViewProtocol

extension SearchAccountViewController: SearchAccountViewProtocol {
    func didReceive(_ viewModel: SearchAccountViewModel) {
        rootView.addressInputView.bind(inputViewModel: viewModel.inputViewModel.inputViewModel)
        guard let selectedAccount = viewModel.inputViewModel.selectedAccount else {
            return
        }

        rootView.addressInputView.bind(accountType: selectedAccount)
    }

    func applyData(_ viewModel: SearchAccountViewModel) {
        self.viewModel = viewModel
        let snapshot = prepareData(viewModel.content)
        applySnapshot(snapshot)
    }

    func didReceive(status: SearchAccountViewModel.Status) {
        statusMessage = status.message
        setNeedsUpdateContentUnavailableConfiguration()

        if status.showsLoader {
            rootView.loadingView.startAnimating()
            rootView.loadingView.isHidden = false
        } else if !rootView.loadingView.isHidden {
            rootView.loadingView.stopAnimating()
            rootView.loadingView.isHidden = true
        }
    }

    func didReceive(selfTransferLoading: Bool) {
        isSelfTransferLoading = selfTransferLoading
        applySnapshot(prepareData(viewModel.content))
    }
}

// MARK: - NavigationBarHiding

extension SearchAccountViewController: NavigationBarHiding {
    var hidesNavigationBar: Bool { true }
}

// MARK: - TopBarItemProviding

extension SearchAccountViewController: TopBarItemProviding {
    var topBarItem: TopBarItem {
        let scanButton = TopBarItem.Button(
            image: .scanGlyph,
            accessibilityLabel: String(localized: .tabScan)
        ) { [weak presenter] in
            presenter?.scanQRCode()
        }
        return TopBarItem(
            title: String(localized: .transferSearchMainTitle),
            back: topBarBack,
            buttons: [scanButton]
        )
    }
}

// MARK: - UITableViewDelegate

extension SearchAccountViewController: UITableViewDelegate {
    func tableView(_ tableView: UITableView, viewForHeaderInSection section: Int) -> UIView? {
        let snapshot = dataSource.snapshot()
        let sections = snapshot.sectionIdentifiers
        let sectionType = sections[safe: section]
        switch sectionType {
        case .recentContacts,
             .contacts,
             .globalSearch:
            let frame = CGRect(
                x: .zero,
                y: .zero,
                width: tableView.frame.width,
                height: self.tableView(tableView, heightForHeaderInSection: section)
            )
            return RecentContactsHeaderView(with: sectionType?.title, frame: frame)
        default: return nil
        }
    }

    func tableView(_: UITableView, heightForHeaderInSection section: Int) -> CGFloat {
        let snapshot = dataSource.snapshot()
        let sectionIdentifier = snapshot.sectionIdentifiers[safe: section]

        switch sectionIdentifier {
        case .recentContacts,
             .contacts,
             .globalSearch:
            return 20
        default:
            return .zero
        }
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)

        let snapshot = dataSource.snapshot()
        guard let section = snapshot.sectionIdentifiers[safe: indexPath.section] else {
            return
        }
        let items = snapshot.itemIdentifiers(inSection: section)
        guard let item = items[safe: indexPath.row] else { return }

        rootView.addressInputView.textField.resignFirstResponder()

        switch item {
        case .selfTransfer:
            guard !isSelfTransferLoading else { return }

            presenter.selectSelfTransfer()
        default:
            presenter.selectAccount(item)
        }
    }
}

private extension TextWithServiceInputView {
    func applyPasteTitle(locale _: Locale = Locale.current) {
        pasteButton.setTitle(
            String(localized: .Common.paste)
        )
    }
}
