import Foundation
import TrUAPIHost

extension Chat.LocalModel {
    func peerMetadata(using registry: ChatExtensionsRegistering) -> Chat.PeerMetadata {
        switch peer {
        case let .person(contact):
            return contact.toPeerMetadata()
        case let .chatExtension(extId, roomId):
            // Name and icon come from the list metadata, so a room reached without the list's
            // wait for the bot still shows the product; input and actions need the bot.
            let listMetadata = peerListMetadata(using: registry)
            let botMetadata = registry.getChatExtensionBot(for: extId)?.peerMetadata ?? .unknown

            return Chat.PeerMetadata(
                name: listMetadata.name,
                icon: listMetadata.icon,
                input: footerInput(for: roomFooter ?? .textInput, roomId: roomId, botInput: botMetadata.input),
                moreActions: botMetadata.moreActions
            )
        }
    }

    /// The row's name and icon: the room's own where it has them, else the peer's.
    func peerListMetadata(using registry: ChatExtensionsRegistering) -> Chat.PeerListMetadata {
        switch peer {
        case let .person(contact):
            return contact.toPeerMetadata().list
        case let .chatExtension(extId, _):
            let extMetadata = registry.peerListMetadata(for: extId) ?? Chat.PeerMetadata.unknown.list

            return Chat.PeerListMetadata(
                name: roomMetadata?.name ?? extMetadata.name,
                icon: roomMetadata?.inlineIcon ?? extMetadata.icon
            )
        }
    }

    func chatWithPeerMetadata(using registry: ChatExtensionsRegistering) -> ChatWithPeerMetadata {
        ChatWithPeerMetadata(chat: self, peerMetadata: peerListMetadata(using: registry))
    }

    func chatMetadata(using registry: ChatExtensionsRegistering) -> ChatMetadata {
        let peerMetadata = peerMetadata(using: registry)

        return ChatMetadata(
            chatId: chatId,
            peerMetadata: peerMetadata,
            state: .created,
            peerSeenOrder: peerSeenOrder,
            roomConfig: roomConfig,
            roomConfigGeneration: roomDeclarations?.configGeneration ?? 0,
            roomPlaceholder: roomDeclarations?.placeholder
        )
    }

    /// The configuration that applies to a product room: the declared one, or the default. Nil for a person chat.
    var roomConfig: ChatRoomConfig? {
        switch peer {
        case .person:
            nil
        case .chatExtension:
            roomDeclarations?.effectiveConfig ?? .hostDefault
        }
    }

    private func footerInput(
        for footer: Chat.RoomFooter,
        roomId: String?,
        botInput: Chat.PeerMetadataInput
    ) -> Chat.PeerMetadataInput {
        switch footer {
        case .textInput:
            botInput
        case .empty:
            .empty
        case let .card(messageType, payload):
            roomId == nil ? .empty : .productCard(messageType: messageType, payload: payload)
        }
    }
}

private extension Chat.RoomMetadata {
    /// Only an inline image can be drawn as it is, so an `https` room icon leaves the bot's in place.
    var inlineIcon: Chat.PeerMetadata.Icon? {
        icon?.inlineImageData.map { .image($0) }
    }
}

extension String {
    /// The bytes of an inline `data:` image with a base64 payload. Nil for other text, for example an `https` URL.
    var inlineImageData: Data? {
        guard hasPrefix("data:"), let payloadStart = range(of: ";base64,") else {
            return nil
        }

        return Data(base64Encoded: String(self[payloadStart.upperBound...]))
    }
}
