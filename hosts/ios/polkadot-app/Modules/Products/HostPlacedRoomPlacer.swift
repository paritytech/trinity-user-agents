import Foundation
import Keystore_iOS
import Operation_iOS
import Products
import TrUAPIHost

/// Draws a host-placed product's chat room before that product has run, so a first launch is not
/// an empty list while the worker downloads and boots. Pocket bundles a card's face for the same
/// reason; Android's chat side uses `ProductChatExtension.defaultRoomMetadata`.
///
/// The product's own `createRoom` finds this row by `(extensionId, roomId)`, answers `exists`, and
/// replaces this name and nil icon with the ones the product gives.
///
/// `ContactsListInteractor` draws the row as soon as `ProductBotProvider` lists the product, under
/// the product's own name and icon until its bot is built.
struct HostPlacedRoomPlacer {
    private let tldProvider: DotNsTldProviding
    private let settingsManager: SettingsManagerProtocol
    private let logger: LoggerProtocol
    private let roomStoreProvider: ProductChatStoreProvider

    init(
        tldProvider: DotNsTldProviding = DotNsTldProviderFacade.shared,
        settingsManager: SettingsManagerProtocol = SettingsManager.shared,
        logger: LoggerProtocol = Logger.shared,
        roomStoreProvider: ProductChatStoreProvider = .shared
    ) {
        self.tldProvider = tldProvider
        self.settingsManager = settingsManager
        self.logger = logger
        self.roomStoreProvider = roomStoreProvider
    }

    /// Places every missing room. Safe to run on every launch.
    func placeRooms() async {
        guard settingsManager.isHostPlacementEnabled else { return }

        // Bounded: this runs detached, so it must not outlive the reason it was started.
        guard let tld = await tldProvider.tldRetrying(attempts: Self.tldAttempts) else { return }

        do {
            for hostPlaced in try HostPlacedProducts.all(tld: tld) {
                await place(hostPlaced)
            }
        } catch {
            logger.error("Failed to list the host-placed rooms on \(tld): \(error)")
        }
    }
}

private extension HostPlacedRoomPlacer {
    /// Roughly a minute, after which the rooms are left to the next launch.
    static var tldAttempts: Int { 20 }

    /// A failure costs the placeholder, not the room: the product's own `createRoom` still runs.
    func place(_ hostPlaced: HostPlacedChat) async {
        do {
            let store = try roomStoreProvider.store()
            _ = try await store.placeRoom(
                productId: hostPlaced.productId.rawValue,
                roomId: hostPlaced.roomId,
                name: hostPlaced.name
            )
        } catch {
            logger.error("Failed to place the room for \(hostPlaced.name): \(error)")
        }
    }
}
