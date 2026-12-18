import Foundation
import TrUAPIHost

/// The participant id that names the user of the host in a product room.
let productUserParticipantId = "user"

extension ChatMessageStatus {
    /// The tick of an outgoing message. `Preparing` is a message on its way. The native chat marks reading on the
    /// room rather than on each message, so `Read` is delivered here and the room's `peerReadOrder` draws it seen.
    var outgoingStatus: Chat.LocalMessage.Status.OutgoingStatus {
        switch self {
        case .preparing: .new
        case .sent: .sent
        case .delivered, .read: .delivered
        case .failed: .failed
        }
    }
}

extension ChatMessageBody {
    /// The text of a text body or the caption of a media body.
    var plainText: String? {
        switch self {
        case let .text(text): text
        case let .richText(text, _): text
        case .event, .call, .payment, .custom: nil
        }
    }

    /// The body as a content kind of the native chat.
    /// A reply quote exists for a text body. This host draws the caption of a media body, and draws a media body
    /// without a caption, a call and a payment as unsupported. Custom bodies are drawn by the product.
    func nativeContent(replyTo: String?) -> Chat.LocalMessage.Content {
        switch self {
        case let .text(text):
            return Self.textContent(text, replyTo: replyTo)
        case let .richText(text, media):
            guard media.isEmpty else { return .unsupported(nil) }
            return text.map { Self.textContent($0, replyTo: replyTo) } ?? .unsupported(nil)
        case let .event(event):
            return event.nativeContent
        case .call, .payment:
            return .unsupported(nil)
        case let .custom(message, alt):
            return .customRendered(
                Chat.LocalMessage.Content.CustomRenderedData(
                    decoderId: MessageDecoderIdentifier.product.rawValue,
                    data: message.payload,
                    identifier: message.messageType,
                    alt: alt
                )
            )
        }
    }

    static func textContent(_ text: String, replyTo: String?) -> Chat.LocalMessage.Content {
        guard let replyTo else {
            return .text(text)
        }
        return .reply(.init(
            messageId: replyTo,
            ownContent: ChatRemoteMessageContent.RichText(text: text, attachments: nil)
        ))
    }

    /// The body the Rust store keeps for a message the user wrote.
    static func userBody(
        for content: Chat.LocalMessage.Content,
        replyTo: inout String?
    ) throws -> ChatMessageBody {
        switch content {
        case let .text(text):
            replyTo = nil
            return .text(text: text)
        case let .reply(reply):
            guard reply.ownContent.attachments?.isEmpty ?? true else {
                throw ProductRoomStoreError.unsupportedUserContent
            }
            replyTo = reply.messageId
            return .text(text: reply.ownContent.text ?? "")
        case let .customRendered(data):
            replyTo = nil
            return .custom(
                message: ChatCustomBody(messageType: data.identifier, payload: data.data),
                alt: data.alt
            )
        default:
            throw ProductRoomStoreError.unsupportedUserContent
        }
    }
}

private extension ChatContactEvent {
    var nativeContent: Chat.LocalMessage.Content {
        switch self {
        case .requestAccepted:
            .chatAccepted(.init(messageId: ""))
        case .contactAdded:
            .contactAdded
        case .leftChat:
            .leftChat
        case .unavailable:
            .compactedMessages(.init(claimIdentifier: Data(), claimTicket: Data(), node: .wssUrl("")))
        case .unsupported:
            .unsupported(nil)
        }
    }
}

extension Chat.RoomFooter {
    init(_ footer: ChatRoomFooter) {
        switch footer {
        case .textInput: self = .textInput
        case .empty: self = .empty
        case let .card(card): self = .card(messageType: card.messageType, payload: card.payload)
        }
    }

    var coreFooter: ChatRoomFooter {
        switch self {
        case .textInput:
            .textInput
        case .empty:
            .empty
        case let .card(messageType, payload):
            .card(ChatCustomMessage(messageType: messageType, payload: payload))
        }
    }
}

extension ChatPreviewMessage {
    /// The message as the chat list draws it in the preview line of the room.
    func previewMessage(productId _: String) -> Chat.RoomPreviewMessage {
        let isFromUser = origin.participantId == productUserParticipantId
        let localStatus: Chat.LocalMessage.Status = isFromUser
            ? .outgoing(status.outgoingStatus)
            : .incoming(status == .delivered ? .new : .seen)

        let related: [Chat.RelatedLocalMessage] = {
            guard let editedAt, let text = body.plainText else { return [] }
            let revision = Chat.RelatedLocalMessage(
                messageId: messageId + "/edit",
                timestamp: editedAt,
                content: .edited(.init(
                    messageId: messageId,
                    newContent: .init(text: text, attachments: nil)
                )),
                status: localStatus
            )
            return [revision]
        }()

        return Chat.RoomPreviewMessage(
            messageId: messageId,
            status: localStatus,
            timestamp: timestamp,
            content: body.nativeContent(replyTo: replyTo),
            relatedMessages: related
        )
    }
}
