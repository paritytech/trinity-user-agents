import CoreData
import Foundation
import Operation_iOS
import TrUAPIHost

/// How the Rust store sees each legacy room after the import.
struct LegacyRoomImportReport: Sendable {
    let ownership: [ProductRoomRef: LegacyRoomOwnership]
}

/// Reads the existing model 61 product rooms and imports each one once into the Rust chat store,
/// before the store serves product rooms. Only explicit product rooms with a room id are read:
/// DMs, roomless bots and internal rows stay native. One room is read and imported at a time; a
/// room the import cannot keep faithfully stays in native storage.
final class LegacyProductRoomImporter: @unchecked Sendable {
    let databaseService: CoreDataServiceProtocol
    let logger: LoggerProtocol

    init(
        databaseService: CoreDataServiceProtocol = UserDataStorageFacade.shared.databaseService,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.databaseService = databaseService
        self.logger = logger
    }

    struct UnsupportedRoomError: Error {
        let reason: String
    }

    struct LegacyRoomHeader: Sendable {
        let identifier: String
        let productId: String
        let roomId: String
        let unreadMessageIds: Set<String>
    }

    func importAll(store: NativeChatStore) async throws -> LegacyRoomImportReport {
        let rooms = try await withTransientRetry {
            try await enumerateProductRooms()
        }
        let productNames = try await withTransientRetry {
            try await loadProductNames()
        }
        var outcomes: [ProductRoomRef: LegacyRoomOwnership] = [:]

        for header in rooms {
            guard let productId = try? ProductId(header.productId) else {
                logger.warning("[chat-store] legacy product room \(header.identifier) stays native: invalid product id")
                continue
            }
            guard !header.roomId.isEmpty else {
                logger.warning("[chat-store] legacy product room \(header.identifier) stays native: empty room id")
                continue
            }
            let ref = ProductRoomRef(productId: header.productId, roomId: header.roomId)

            // The legacy key cannot distinguish localhost's "port:room" from localhost:port's "room".
            if productId.rawValue == "localhost", let colon = header.roomId.firstIndex(of: ":") {
                let port = String(header.roomId[..<colon])
                let roomName = String(header.roomId[header.roomId.index(after: colon)...])
                if let local = try? ProductId("localhost:\(port)"), !roomName.isEmpty {
                    _ = try await blockPermanently(productId: local, roomId: roomName, store: store)
                    _ = try await blockPermanently(productId: productId, roomId: header.roomId, store: store)
                    outcomes[ProductRoomRef(productId: local.rawValue, roomId: roomName)] = .blocked
                    outcomes[ref] = .blocked
                    continue
                }
            }

            outcomes[ref] = try await importRoom(
                header,
                productId: productId,
                productNames: productNames,
                store: store
            )
        }

        return LegacyRoomImportReport(ownership: outcomes)
    }
}
