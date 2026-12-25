import class TrUAPIHost.CoreRemoteConfigStore
import class TrUAPIHost.Stack
import struct TrUAPIHost.ProductId
import ChainRegistry
import Foundation
import PolkadotUI
import Products
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import UIKit
@testable import polkadot_app

/// The Wallet tab is the Pocket's only surface, and it follows the collection
/// from storage. A card entering or leaving reaches it whoever put it there,
/// including the core removing one through a product's own bridge.
@MainActor
struct WalletMainPocketTests {
    /// A removal the core made through a product's bridge writes to the same
    /// storage and nothing announces it, so the tab has to see it by following.
    @Test
    func showsACardLeavingTheCollection() async throws {
        let collection = InMemoryPocketCardStore([loyalty])
        let presenter = RecordingPresenter()
        let interactor = try makeInteractor(collection: collection, presenter: presenter)

        interactor.setup()
        try await presenter.waitForCards { $0.contains(loyalty.key) }
        #expect(presenter.pocketCards.last?.contains { $0.key == loyalty.key } == true)

        try await collection.removeCard(loyalty.key)
        try await presenter.waitForCards { !$0.contains(loyalty.key) }

        #expect(presenter.pocketCards.last?.contains { $0.key == loyalty.key } == false)
    }

    /// The collectibles page is the stash product, named under the stack's own
    /// suffix, so a fixed suffix opens a page that exists on one network only.
    /// It reads the collection over the host's chain connection, which it gets
    /// only when opened as a product.
    @Test
    func viewingCollectiblesOpensStashOnTheStackNetworkAsAProduct() async throws {
        let screen = try CollectiblesScreen(stack: TestStacks.paseoNextV2())

        screen.presenter.setup()
        try await screen.view.waitForCollectibles()
        screen.presenter.showCollectibles()

        #expect(screen.view.showsCollectibles)
        #expect(try screen.wireframe.openedProduct == ProductId("stash.paseo"))
    }

    /// The Balance card opens its screen from the Wallet, so a tap on it must reach the wireframe that pushes it.
    @Test
    func openingTheBalanceCardShowsItsScreen() throws {
        let screen = try CollectiblesScreen(stack: nil)

        screen.presenter.showBalanceCard()

        #expect(screen.wireframe.showedBalanceCard)
    }

    /// The remote switch pulls the card from every installed app without a
    /// release.
    @Test
    func theRemoteSwitchPullsTheCollectiblesCard() async throws {
        let screen = try CollectiblesScreen(stack: TestStacks.paseoNextV2(), collectiblesEnabled: false)

        screen.presenter.setup()

        await #expect(throws: TimeoutError.self) {
            try await screen.view.waitForCollectibles(within: .milliseconds(200))
        }
    }
}

// MARK: - Fixtures

private let loyalty = PocketCardEntry(
    key: PocketCardKey(productId: try! ProductId("game.paseo"), cardId: PocketCardId(value: "loyalty")),
    title: "Loyalty",
    privileged: false
)

@MainActor
private func makeInteractor(
    collection: InMemoryPocketCardStore = InMemoryPocketCardStore(),
    presenter: RecordingPresenter? = nil,
    stack: Stack? = nil,
    collectiblesEnabled: Bool = false
) throws -> WalletMainInteractor {
    let hostStack = try stack ?? TestStacks.paseoNextV2()
    let coreRemoteConfig = CoreRemoteConfigStore.open(storage: nil)
    coreRemoteConfig.forwardRemoteValues { $0 == "collectibles_enabled" ? String(collectiblesEnabled) : nil }

    let interactor = WalletMainInteractor(
        pocket: ProductPocketService(collection: collection),
        stack: stack,
        hostProvider: ProductHostFactory(stack: hostStack),
        coreRemoteConfig: coreRemoteConfig
    )
    interactor.presenter = presenter
    return interactor
}

@MainActor
private final class RecordingPresenter: WalletMainInteractorOutputProtocol {
    private(set) var pocketCards: [[PocketCardViewModel]] = []
    private let shown: AsyncStream<Set<PocketCardKey>>
    private let continuation: AsyncStream<Set<PocketCardKey>>.Continuation

    init() {
        (shown, continuation) = AsyncStream<Set<PocketCardKey>>.makeStream()
    }

    func didReceiveCollectibles(page _: ProductPage) {}

    func didReceive(pocketCards: [PocketCardViewModel]) {
        self.pocketCards.append(pocketCards)
        continuation.yield(Set(pocketCards.map(\.key)))
    }

    /// Returns once the presenter has shown a card list matching `predicate`,
    /// failing rather than hanging if it never does.
    func waitForCards(where predicate: @escaping @Sendable (Set<PocketCardKey>) -> Bool) async throws {
        try await withTimeout(.hangGuard) { [shown] in
            for await keys in shown where predicate(keys) {
                return
            }
            throw CancellationError()
        }
    }
}

/// The Wallet tab from its presenter down, with the screen and the navigation
/// it would reach recorded.
@MainActor
private struct CollectiblesScreen {
    let view = RecordingWalletView()
    let wireframe = RecordingWireframe()
    let presenter: WalletMainPresenter

    init(
        stack: Stack?,
        collectiblesEnabled: Bool = true
    ) throws {
        let interactor = try makeInteractor(stack: stack, collectiblesEnabled: collectiblesEnabled)
        presenter = WalletMainPresenter(
            interactor: interactor,
            wireframe: wireframe
        )
        interactor.presenter = presenter
        presenter.view = view
    }
}

private final class RecordingWalletView: UIViewController, WalletMainViewProtocol {
    private(set) var showsCollectibles = false
    private let availability: AsyncStream<Bool>
    private let continuation: AsyncStream<Bool>.Continuation

    init() {
        (availability, continuation) = AsyncStream<Bool>.makeStream()
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func didReceive(isCollectiblesAvailable: Bool) {
        showsCollectibles = isCollectiblesAvailable
        continuation.yield(isCollectiblesAvailable)
    }

    /// Returns once the collectibles card has been offered, failing rather than hanging if it never is.
    func waitForCollectibles(within limit: Duration = .hangGuard) async throws {
        try await withTimeout(limit) { [availability] in
            for await isAvailable in availability where isAvailable {
                return
            }
            throw CancellationError()
        }
    }

    func didReceive(pocketCards _: [PocketCardViewModel]) {}
    func frame(of _: PocketItem) -> CGRect? { nil }
    var openItem: PocketItem? { nil }
    func setOpenItem(_: PocketItem?) {}
    func moveOpenItem(by _: CGSize, clearance _: CGFloat, animatedOver _: TimeInterval?) {}
}

@MainActor
private final class RecordingWireframe: WalletMainWireframeProtocol {
    private(set) var openedProduct: ProductId?
    private(set) var showedBalanceCard = false

    func showBalanceCard() {
        showedBalanceCard = true
    }

    func showCollectibles(page: ProductPage) {
        openedProduct = page.host.toDotDomain()
    }

    func showPocketCard(_: PocketCardViewModel) {}
    func confirmPocketCardRemoval(_: PocketCardViewModel, onConfirm _: @escaping () -> Void) {}
}
