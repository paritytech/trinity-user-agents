import Foundation

enum IncomingMessagePlacement {
    case latest
    case inPlaceOf(compacted: Chat.LocalMessage)
}
