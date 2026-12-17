import CoreData
import Foundation
import TrUAPIHost

extension LegacyProductRoomImporter {
    func enumerateProductRooms() async throws -> [LegacyRoomHeader] {
        try await databaseService.performRead { context in
            let request: NSFetchRequest<CDChat> = CDChat.fetchRequest()
            request.predicate = NSPredicate(
                format: "%K == %d AND %K != nil",
                #keyPath(CDChat.chatType),
                Int16(Chat.Id.ChatType.chatExtension.rawValue),
                #keyPath(CDChat.roomMetadata)
            )
            request.sortDescriptors = [NSSortDescriptor(key: #keyPath(CDChat.identifier), ascending: true)]

            let chats = try context.fetch(request)
            return chats.compactMap { chat in
                guard
                    let identifier = chat.identifier,
                    let productId = chat.chatTypeContext,
                    !productId.isEmpty,
                    let roomId = chat.roomMetadata?.chatRelativeId,
                    !roomId.isEmpty
                else {
                    return nil
                }
                let unreadIds = (chat.unreadMessages as? Set<CDChatUnreadMessage>)?.compactMap(\.messageId) ?? []
                return LegacyRoomHeader(
                    identifier: identifier,
                    productId: productId,
                    roomId: roomId,
                    unreadMessageIds: Set(unreadIds)
                )
            }
        }
    }

    func loadProductNames() async throws -> [String: String] {
        try await databaseService.performRead { context in
            let request: NSFetchRequest<CDProduct> = CDProduct.fetchRequest()
            let products = try context.fetch(request)
            var names: [String: String] = [:]
            for product in products {
                if let id = product.identifier, let name = product.name, !name.isEmpty {
                    names[id] = name
                }
            }
            return names
        }
    }

    func readRoom(
        _ header: LegacyRoomHeader,
        productId: ProductId,
        productNames: [String: String]
    ) async throws -> ImportedProductRoom {
        try await databaseService.performRead { context in
            let request: NSFetchRequest<CDChat> = CDChat.fetchRequest()
            request.predicate = .chat(for: header.identifier)
            request.fetchLimit = 1
            guard let chat = try context.fetch(request).first else {
                throw UnsupportedRoomError(reason: "room row disappeared during import")
            }

            let messageRequest: NSFetchRequest<CDChatMessage> = CDChatMessage.fetchRequest()
            messageRequest.predicate = .messages(in: chat)
            messageRequest.sortDescriptors = [
                NSSortDescriptor(key: #keyPath(CDChatMessage.order), ascending: true),
                NSSortDescriptor(key: #keyPath(CDChatMessage.timestamp), ascending: true)
            ]
            let entities = try context.fetch(messageRequest)

            if entities.contains(where: { entity in
                entity.contentType == Int16(Chat.LocalMessage.Content.ContentType.edited.rawValue)
                    || ((entity.relatedMessages as? Set<CDChatMessage>)?.isEmpty == false)
            }) {
                throw UnsupportedRoomError(reason: "room holds edit revisions")
            }

            let reactions = try Self.unseenReactions(in: entities, unreadIds: header.unreadMessageIds)
            let messages = try entities.filter { !Self.isReaction($0) }.map { entity in
                try self.importMessage(
                    entity: entity,
                    productId: productId,
                    unreadIds: header.unreadMessageIds,
                    unseenReactions: reactions
                )
            }

            let storedName = chat.roomMetadata?.name ?? ""
            let productName = productNames[header.productId] ?? ""
            let name = !storedName.isEmpty ? storedName : productName
            guard !name.isEmpty else {
                throw UnsupportedRoomError(reason: "room has no name")
            }
            guard let createdAt = chat.createdAt else {
                throw UnsupportedRoomError(reason: "room has no creation time")
            }
            let createdAtMs = Int64((createdAt.timeIntervalSince1970 * 1000).rounded())
            guard createdAtMs >= 0 else {
                throw UnsupportedRoomError(reason: "room creation time is negative")
            }

            let footer: Chat.RoomFooter
            if let storedFooter = chat.footer {
                guard let decoded = Chat.RoomFooter(storedValue: storedFooter) else {
                    throw UnsupportedRoomError(reason: "room footer does not decode")
                }
                footer = decoded
            } else {
                footer = .textInput
            }

            return ImportedProductRoom(
                productId: productId,
                roomId: header.roomId,
                name: name,
                icon: Self.legacyIcon(chat.roomMetadata?.icon),
                footer: footer.coreFooter,
                createdAt: UInt64(createdAtMs),
                messages: messages
            )
        }
    }
}
