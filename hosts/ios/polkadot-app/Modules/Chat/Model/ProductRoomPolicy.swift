import Foundation
import TrUAPIHost

/// What a product room offers. The core decides it (`chatRoomPolicy`) from the declarations of the product and,
/// for each aspect that the product does not declare, from the host defaults.
struct ProductRoomPolicy: Equatable {
    enum MessageStore: Equatable {
        /// The host database keeps the messages. `post_message` and feed updates write to it.
        case host
        /// The product keeps the messages, and the host keeps a page cache (`product_source`).
        case product
    }

    /// What the room shows below its messages (`set_room_footer`).
    enum Footer: Equatable {
        case input
        case empty
    }

    let messageStore: MessageStore
    let footer: Footer
    /// The product keeps the messages, so the host tells it which message the user saw.
    let reportsSeen: Bool
    /// Goes up by one at each configuration change that the product makes, so an open room knows to reload.
    var configGeneration: Int64 = 0
}

extension ProductRoomPolicy {
    /// The policy of a room that declares nothing.
    static let defaults = ProductRoomPolicy(footer: nil, declarations: nil)

    /// The policy of a room from what its product declared. A nil value of a declaration uses the default.
    init(footer: Chat.RoomFooter?, declarations: Chat.RoomDeclarations?) {
        let policy = chatRoomPolicy(storedConfig: declarations?.config, footer: footer?.kind)

        self.init(
            messageStore: policy.config.productSource ? .product : .host,
            footer: policy.showsInput ? .input : .empty,
            reportsSeen: policy.reportsSeen,
            configGeneration: declarations?.configGeneration ?? 0
        )
    }
}

private extension Chat.RoomFooter {
    var kind: ChatRoomFooterKind {
        switch self {
        case .textInput: .textInput
        case .empty: .empty
        case .card: .card
        }
    }
}

extension Chat.LocalModel {
    /// The policy of a product room, or nil for a person chat.
    var roomPolicy: ProductRoomPolicy? {
        switch peer {
        case .person:
            nil
        case .chatExtension:
            ProductRoomPolicy(footer: roomFooter, declarations: roomDeclarations)
        }
    }
}

extension ProductRoomPolicy.Footer {
    /// True when the footer is the host input, so the user can reply and react.
    var showsInput: Bool {
        if case .input = self { true } else { false }
    }
}
