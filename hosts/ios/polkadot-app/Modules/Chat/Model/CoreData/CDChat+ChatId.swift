import Foundation

extension CDChat {
    var chatId: Chat.Id? {
        identifier.flatMap(Chat.Id.fromRawRepresentation)
    }
}
