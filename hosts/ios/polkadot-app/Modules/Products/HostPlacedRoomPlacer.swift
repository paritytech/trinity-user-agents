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
    private let chatRepository: AnyDataProviderRepository<Chat.LocalModel>
    private let tld: String
    private let settingsManager: SettingsManagerProtocol
    private let logger: LoggerProtocol

    init(
        chatRepositoryFactory: ChatRepositoryMaking = ChatRepositoryFactory(),
        tld: String = TrUAPIBundledStack.tld,
        settingsManager: SettingsManagerProtocol = SettingsManager.shared,
        logger: LoggerProtocol = Logger.shared
    ) {
        chatRepository = chatRepositoryFactory.createRepository(forFilter: nil)
        self.tld = tld
        self.settingsManager = settingsManager
        self.logger = logger
    }

    /// Places every missing room. Safe to run on every launch.
    func placeRooms() async {
        guard settingsManager.isHostPlacementEnabled else { return }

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
    /// A failure costs the placeholder, not the room: the product's own `createRoom` still runs.
    func place(_ hostPlaced: HostPlacedChat) async {
        do {
            let extensionId = hostPlaced.productId.rawValue
            let chatId = Chat.Id.chatExtension(extensionId, roomId: hostPlaced.roomId)

            let existing = try await chatRepository
                .fetchOperation(by: { chatId.rawRepresentation }, options: RepositoryFetchOptions())
                .asyncExecute()

            guard existing == nil else { return }

            let chat = Chat.LocalModel.newChatWithRoom(
                extensionId: extensionId,
                roomId: hostPlaced.roomId,
                roomMetadata: Chat.RoomMetadata(
                    chatRelativeId: hostPlaced.roomId,
                    name: hostPlaced.name,
                    icon: nil
                )
            )

            try await chatRepository.saveOperation({ [chat] }, { [] }).asyncExecute()
        } catch {
            logger.error("Failed to place the room for \(hostPlaced.name): \(error)")
        }
    }
}
