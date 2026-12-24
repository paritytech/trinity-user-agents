import PolkadotUI

@MainActor
protocol TopBarItemProviding: AnyObject {
    var topBarItem: TopBarItem { get }
    var onTopBarItemChanged: (() -> Void)? { get set }
}
