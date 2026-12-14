import Foundation
import TrUAPIHost

extension Chat {
    /// The reserved participant ids of Chat Extension v2.
    enum ProductParticipant {
        /// The product itself. Its reaction keeps the identifier of a reaction of the first version.
        static let product = "product"
    }

    /// The ids under which the store keeps the messages of a product room. The core makes them from the text form
    /// of the chat id, which is `Chat.Id.rawRepresentation` on this host.
    enum ProductMessageId {
        static func chatKey(of chatId: Chat.Id) -> String {
            chatId.rawRepresentation
        }

        static func stored(_ productMessageId: String, in chatId: Chat.Id) -> MessageId {
            chatStoredMessageId(chatKey: chatKey(of: chatId), messageId: productMessageId)
        }

        /// The id under which the product knows a stored message.
        static func product(_ storedId: MessageId, in chatId: Chat.Id) -> String {
            chatProductMessageId(chatKey: chatKey(of: chatId), storedId: storedId)
        }

        /// The id of the one edit record that the store keeps for an edited message. It starts with `edit/`, and
        /// no message of a product room does: the id of a pushed message starts with the chat id, and the host
        /// gives the other messages UUIDs. So an edit record does not take the id of a message.
        static func editRecord(of storedId: MessageId) -> MessageId {
            "edit/" + storedId
        }
    }
}
