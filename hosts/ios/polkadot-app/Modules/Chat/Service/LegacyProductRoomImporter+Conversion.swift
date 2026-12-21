import CoreData
import Foundation
import TrUAPIHost

extension LegacyProductRoomImporter {
    struct ReactionKey: Hashable {
        let target: String
        let emoji: String
        let originType: Int16
        let originKey: String?
    }

    static func isReaction(_ entity: CDChatMessage) -> Bool {
        Chat.LocalMessage.Content.ContentType(rawValue: UInt8(clamping: entity.contentType))?.isReaction == true
    }

    // Core Data folds the reactions on each target, but tracks unread state by event id.
    static func unseenReactions(in rows: [CDChatMessage], unreadIds: Set<String>) throws -> Set<ReactionKey> {
        var unseen: Set<ReactionKey> = []
        for row in rows where isReaction(row) {
            let target: String
            let emoji: String
            let added: Bool
            let content: Chat.LocalMessage.Content
            do {
                content = try ChatMessageEntityMapper.getContent(from: row)
            } catch {
                throw UnsupportedRoomError(reason: "reaction event does not decode: \(error)")
            }
            switch content {
            case let .reacted(content):
                target = content.messageId
                emoji = content.emoji
                added = true
            case let .reactionRemoved(content):
                target = content.messageId
                emoji = content.emoji
                added = false
            default: throw UnsupportedRoomError(reason: "invalid reaction event")
            }
            let key = ReactionKey(target: target, emoji: emoji, originType: row.originType, originKey: row.originKey)
            if added, let id = row.messageId, unreadIds.contains(id) {
                unseen.insert(key)
            } else {
                unseen.remove(key)
            }
        }
        return unseen
    }

    func importMessage(
        entity: CDChatMessage,
        productId: ProductId,
        unreadIds: Set<String>,
        unseenReactions: Set<ReactionKey>,
        edits: [LegacyEdit]
    ) throws -> ImportedChatMessage {
        guard let messageId = entity.messageId, !messageId.isEmpty else {
            throw UnsupportedRoomError(reason: "message has no id")
        }
        guard let origin = Chat.LocalMessage.Origin(rawType: entity.originType, rawKey: entity.originKey) else {
            throw UnsupportedRoomError(reason: "message \(messageId) has an invalid origin")
        }
        guard let status = Chat.LocalMessage.Status(rawValue: entity.status) else {
            throw UnsupportedRoomError(reason: "message \(messageId) has an invalid status")
        }
        let content: Chat.LocalMessage.Content
        do {
            content = try ChatMessageEntityMapper.getContent(from: entity)
        } catch {
            throw UnsupportedRoomError(reason: "message \(messageId) does not decode: \(error)")
        }

        let author: ChatMessageAuthor
        let participantId: String
        switch origin {
        case .user:
            author = .user
            participantId = "user"
        case let .chatExtension(extensionId):
            if extensionId == productId.rawValue {
                author = .product
                participantId = "product"
            } else {
                author = .other
                participantId = "other"
            }
        case .contact:
            author = .other
            participantId = "other"
        }

        let (originalBody, replyTo) = try Self.body(content, messageId: messageId)
        let isUserText: Bool = switch (origin, content) {
        case (.user, .text), (.user, .reply): true
        default: false
        }
        let edited = try Self.editedState(
            original: originalBody,
            edits: edits,
            messageId: messageId,
            isUserText: isUserText
        )
        let reactions = Self.importReactions(
            entity.reactions as? Set<CDChatMessageReaction> ?? [],
            target: messageId,
            productId: productId,
            unseen: unseenReactions
        )
        return ImportedChatMessage(
            messageId: messageId,
            author: author,
            originParticipantId: participantId,
            timestamp: UInt64(bitPattern: entity.timestamp),
            body: edited.body,
            status: Self.coreStatus(status),
            replyTo: replyTo,
            editedAt: edited.editedAt,
            revision: edited.revision,
            order: entity.order,
            unread: author != .user && unreadIds.contains(messageId),
            reactions: reactions
        )
    }

    static func body(_ content: Chat.LocalMessage.Content, messageId: String) throws -> (ChatMessageBody, String?) {
        switch content {
        case let .text(text):
            return (.text(text: text), nil)
        case let .reply(reply):
            guard reply.ownContent.attachments == nil || reply.ownContent.attachments?.isEmpty == true else {
                throw UnsupportedRoomError(reason: "message \(messageId) replies with attachments")
            }
            return (.text(text: reply.ownContent.text ?? ""), reply.messageId)
        case let .customRendered(data):
            guard data.decoderId == MessageDecoderIdentifier.product.rawValue else {
                throw UnsupportedRoomError(reason: "message \(messageId) belongs to another renderer")
            }
            let message = ChatCustomBody(messageType: data.identifier, payload: data.data)
            return (.custom(message: message, alt: data.alt), nil)
        default:
            throw UnsupportedRoomError(reason: "message \(messageId) has an unsupported content type")
        }
    }

    static func importReactions(
        _ rows: Set<CDChatMessageReaction>,
        target: String,
        productId: ProductId,
        unseen: Set<ReactionKey>
    ) -> [ImportedChatReaction] {
        let reactions: [ImportedChatReaction] = rows.compactMap { reaction in
            guard let emoji = reaction.emoji, !emoji.isEmpty else { return nil }
            let reactionOrigin = Chat.LocalMessage.Origin(
                rawType: reaction.originType,
                rawKey: reaction.originKey
            )
            let participant: String
            switch reactionOrigin {
            case .user?:
                participant = "user"
            case let .chatExtension(extensionId)? where extensionId == productId.rawValue:
                participant = "product"
            default:
                participant = "other"
            }
            let key = ReactionKey(
                target: target, emoji: emoji, originType: reaction.originType, originKey: reaction.originKey
            )
            return ImportedChatReaction(
                participantId: participant,
                emoji: emoji,
                seen: participant == "user" || !unseen.contains(key)
            )
        }
        return reactions.sorted { left, right in
            left.emoji == right.emoji
                ? left.participantId < right.participantId
                : left.emoji < right.emoji
        }
    }

    private static func coreStatus(_ status: Chat.LocalMessage.Status) -> ChatMessageStatus {
        switch status {
        case .incoming(.new):
            .sent
        case .incoming(.seen):
            .read
        case .outgoing(.new):
            .preparing
        case .outgoing(.sent):
            .sent
        case .outgoing(.delivered):
            .delivered
        case .outgoing(.read):
            .read
        case .outgoing(.failed):
            .failed
        }
    }

    static func legacyIcon(_ text: String?) -> ImageSource? {
        guard let text, !text.isEmpty, let comma = text.firstIndex(of: ","), comma > text.startIndex else {
            return nil
        }
        let header = text[..<comma].lowercased()
        guard header.hasPrefix("data:"), header.hasSuffix(";base64") else { return nil }
        let mediaType = String(header.dropFirst("data:".count).dropLast(";base64".count))
        guard let bytes = Data(base64Encoded: String(text[text.index(after: comma)...])),
              !bytes.isEmpty, bytes.count <= 64 * 1024
        else {
            return nil
        }
        let matches: Bool
        switch mediaType {
        case "image/png":
            let signature: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
            matches = bytes.count >= signature.count && Array(bytes.prefix(signature.count)) == signature
        case "image/jpeg":
            let prefix = Array(bytes.prefix(3))
            matches = prefix.count == 3 && prefix[0] == 0xFF && prefix[1] == 0xD8 && prefix[2] == 0xFF
        case "image/webp":
            let bytes = [UInt8](bytes)
            matches = bytes.count >= 12
                && Array(bytes[0..<4]) == Array("RIFF".utf8)
                && Array(bytes[8..<12]) == Array("WEBP".utf8)
        default:
            matches = false
        }
        return matches ? .inline(bytes) : nil
    }
}
