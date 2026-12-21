import Foundation
import Products
import TrUAPIHost

final class WalletMainInteractor {
    weak var presenter: WalletMainInteractorOutputProtocol?

    private let pocket: ProductPocketService?
    private let stack: Stack?
    private let hostProvider: ProductHostProviding
    private let coreRemoteConfig: CoreRemoteConfigStoreProtocol
    private var resolutionTask: Task<Void, Never>?
    private var pocketTask: Task<Void, Never>?

    init(
        pocket: ProductPocketService?,
        stack: Stack?,
        hostProvider: ProductHostProviding,
        coreRemoteConfig: CoreRemoteConfigStoreProtocol
    ) {
        self.pocket = pocket
        self.stack = stack
        self.hostProvider = hostProvider
        self.coreRemoteConfig = coreRemoteConfig
    }

    deinit {
        resolutionTask?.cancel()
        pocketTask?.cancel()
    }
}

extension WalletMainInteractor: WalletMainInteractorInputProtocol {
    func setup() {
        guard resolutionTask == nil else { return }

        followPocket()

        showCollectibles()
    }

    /// Removal is the store's, not the tab's: the collection is followed, so
    /// the card leaves the screen when it leaves storage rather than because
    /// this said so.
    func removePocketCard(_ card: PocketCardViewModel) {
        guard let collection = pocket?.collection else { return }

        Task { _ = try? await collection.removeCard(card.key) }
    }
}

private extension WalletMainInteractor {
    /// The collectibles page is the stash product on the stack's network.
    func showCollectibles() {
        guard coreRemoteConfig.isOn(.collectiblesEnabled) else { return }

        resolutionTask = Task { [weak presenter, stack, hostProvider] in
            guard
                let productId = PrivilegedProducts.collectibles(stack: stack),
                let host = try? await hostProvider.resolveHost(rawString: productId.rawValue),
                let presenter
            else { return }

            await MainActor.run {
                presenter.didReceiveCollectibles(page: ProductPage(host: host))
            }
        }
    }

    /// The cards come from the Pocket rather than from storage directly, so the
    /// tab shows what the host holds without waiting on any product's worker,
    /// and shows every change whoever made it, the core removing a card
    /// included.
    func followPocket() {
        guard let pocket else { return }

        pocketTask = Task { [weak self] in
            do {
                for try await cards in pocket.cards() {
                    guard let self else { return }

                    await show(cards)
                }
            } catch {
                Logger.shared.error("[pocket] the wallet tab stopped following the collection: \(error)")
            }
        }
    }

    func show(_ cards: [PocketCardViewModel]) async {
        await MainActor.run {
            presenter?.didReceive(pocketCards: cards)
        }
    }
}
