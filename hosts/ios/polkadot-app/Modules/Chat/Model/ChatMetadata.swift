import Foundation

struct ChatMetadata: Equatable {
    enum State: Equatable {
        case created
        case pending
    }

    let chatId: Chat.Id
    let peerMetadata: Chat.PeerMetadata
    let state: State
    let peerSeenOrder: UInt64
    /// The text a product room shows while it has no messages. Nil shows nothing.
    var roomPlaceholder: String?
    /// The product room's description, shown under the room name when declared.
    var roomDescription: String?
}
