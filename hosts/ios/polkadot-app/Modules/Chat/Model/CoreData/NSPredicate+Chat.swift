import Foundation
import SubstrateSdk

extension NSPredicate {
    static func chat(for identifier: String) -> NSPredicate {
        NSPredicate(format: "%K == %@", #keyPath(CDChat.identifier), identifier)
    }

    static func chatWithNonBlockedContact() -> NSPredicate {
        NSPredicate(
            format: "%K == NO OR %K == nil",
            #keyPath(CDChat.contact.isBlocked),
            #keyPath(CDChat.contact.isBlocked)
        )
    }

    static func chatWithContact(for accountId: AccountId) -> NSPredicate {
        let chatContactId = Chat.Id.person(accountId)

        return NSPredicate(format: "%K == %@", #keyPath(CDChat.identifier), chatContactId.rawRepresentation)
    }

    /// Every chat of the extension, including the roomless one a native product posts into.
    static func chatsForExtension(_ extensionId: ChatExtension.Id) -> NSPredicate {
        let extensionType = NSPredicate(
            format: "%K == %d",
            #keyPath(CDChat.chatType),
            Chat.Id.ChatType.chatExtension.rawValue
        )

        let extensionMatch = NSPredicate(
            format: "%K == %@",
            #keyPath(CDChat.chatTypeContext),
            extensionId
        )

        return NSCompoundPredicate(andPredicateWithSubpredicates: [extensionType, extensionMatch])
    }

    static func roomChatsForExtension(_ extensionId: ChatExtension.Id) -> NSPredicate {
        let hasRoom = NSPredicate(
            format: "%K != nil",
            #keyPath(CDChat.roomMetadata)
        )

        return NSCompoundPredicate(andPredicateWithSubpredicates: [chatsForExtension(extensionId), hasRoom])
    }

    static func chatWithActiveIncomingRequests() -> NSPredicate {
        let attachedRequestPredicate = NSPredicate(format: "%K != nil", #keyPath(CDChat.contact.chatRequest))

        let personTypePredicate = NSPredicate(
            format: "%K == %d",
            #keyPath(CDChat.chatType),
            Chat.Id.ChatType.person.rawValue
        )

        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            personTypePredicate,
            attachedRequestPredicate
        ])
    }

    /// Accepted contact chats holding a seen mark; `cutoff` keeps those whose contact changed at or after it.
    static func chatsWithSeenState(modifiedAtOrAfter cutoff: Date?) -> NSPredicate {
        let marked = NSPredicate(
            format: "%K != nil AND %K == nil AND (%K > 0 OR %K > 0)",
            #keyPath(CDChat.contact),
            #keyPath(CDChat.contact.chatRequest),
            #keyPath(CDChat.peerSeenOrder),
            #keyPath(CDChat.lastSentSeenOrder)
        )

        guard let cutoff else { return marked }

        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            marked,
            NSPredicate(format: "%K >= %@", #keyPath(CDChat.contact.modifiedAt), cutoff as NSDate)
        ])
    }
}
