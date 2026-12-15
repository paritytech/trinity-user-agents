import Foundation
import TrUAPIHost

struct ChatMetadata: Equatable {
    enum State: Equatable {
        case created
        case pending
    }

    let chatId: Chat.Id
    let peerMetadata: Chat.PeerMetadata
    let state: State
    let peerSeenOrder: UInt64
    /// The configuration that applies to a product room. Nil for a person chat.
    var roomConfig: ChatRoomConfig?
    /// Goes up by one at each configuration change that the product makes, so an open room knows to reload.
    var roomConfigGeneration: Int64 = 0
    /// The text that a product room shows while it has no messages. Nil shows nothing.
    var roomPlaceholder: String?
}
