import Foundation
import UIKit
internal import SnapKit

public class DiffableCollectionViewProviderView<SectionIdType: Hashable, ItemIdType: Hashable>:
    UIView,
    DiffableCollectionViewProviding {
    public typealias ItemIdentifierType = ItemIdType
    public typealias SectionIdentifierType = SectionIdType

    public lazy var layout: UICollectionViewLayout = createLayout()

    public lazy var collectionView: UICollectionView = .init(frame: .zero, collectionViewLayout: layout)

    public lazy var dataSource: DataSourceType = createDataSource()

    public lazy var sectionProviders: [SectionProviderType] = []

    public var itemProviderMap: [ItemIdType: ItemProviderType] = [:]

    public var isEmpty: Bool {
        itemProviderMap.isEmpty
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        baseSetup()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        baseSetup()
    }

    open func baseSetup() {
        setupViews()
        registerCells()
        updateSections()
        applySnapshot()
    }

    open func setupViews() {
        collectionView.backgroundColor = .systemBackground
        addSubview(collectionView)
        collectionView.snp.makeConstraints {
            $0.edges.equalToSuperview()
        }
    }

    open func createLayout() -> UICollectionViewCompositionalLayout {
        let layout = UICollectionViewCompositionalLayout { [unowned self] section, environment in
            let provider = sectionProviders[section].sectionLayoutProvider
            return provider(section, environment)
        }
        return layout
    }

    open func registerCells() {
        // implement
    }

    open func updateSections() {
        // implement
    }

    public func updateCells() {
        var snapshot = dataSource.snapshot()
        let itemsToReconfigure = Self.itemsLeftToReconfigure(
            snapshot.itemIdentifiers,
            afterRefreshingInPlace: visibleContent()
        )
        guard !itemsToReconfigure.isEmpty else { return }
        snapshot.reconfigureItems(itemsToReconfigure)
        dataSource.apply(snapshot)
    }

    struct VisibleContent {
        let cell: UICollectionViewCell
        let configuration: any UIContentConfiguration
    }

    static func itemsLeftToReconfigure(
        _ items: [ItemIdType],
        afterRefreshingInPlace visibleContent: [ItemIdType: VisibleContent]
    ) -> [ItemIdType] {
        items.filter { item in
            guard let content = visibleContent[item] else { return true }
            return !content.cell.refreshInPlace(with: content.configuration)
        }
    }
}

private extension DiffableCollectionViewProviderView {
    func visibleContent() -> [ItemIdType: VisibleContent] {
        var contentByItem: [ItemIdType: VisibleContent] = [:]
        for indexPath in collectionView.indexPathsForVisibleItems {
            guard let item = dataSource.itemIdentifier(for: indexPath),
                  let provider = itemProviderMap[item],
                  let cell = collectionView.cellForItem(at: indexPath) else { continue }
            contentByItem[item] = VisibleContent(cell: cell, configuration: provider.configuration)
        }
        return contentByItem
    }
}

private extension UICollectionViewCell {
    // Reconfiguring the item can make UIKit replace the content view, which cancels a touch in progress.
    // The hosting view of a SwiftUI card takes only a hosting configuration, so it gets back the one the cell reports.
    func refreshInPlace(with itemConfiguration: any UIContentConfiguration) -> Bool {
        guard let contentView = contentView as? UIContentView else { return false }
        if contentView.supports(itemConfiguration) {
            contentView.configuration = itemConfiguration
            return true
        }
        guard itemConfiguration is SwiftUIContentConfiguration,
              let heldConfiguration = contentConfiguration,
              contentView.supports(heldConfiguration) else { return false }
        contentView.configuration = heldConfiguration
        return true
    }
}
