import Foundation
import SubstrateSdk

extension NSPredicate {
    static func contactsAcceptedAtOrAfter(_ date: Date) -> NSPredicate {
        NSPredicate(
            format: "%K >= %@",
            #keyPath(CDChatContact.acceptedAt),
            date as NSDate
        )
    }

    static var acceptedContacts: NSPredicate {
        NSPredicate(
            format: "%K == nil",
            #keyPath(CDChatContact.chatRequest)
        )
    }

    static func removedChatsAtOrAfter(_ date: Date) -> NSPredicate {
        NSPredicate(
            format: "%K >= %@",
            #keyPath(CDRemovedChat.removedAt),
            date as NSDate
        )
    }

    static func removedChat(for accountId: AccountId) -> NSPredicate {
        NSPredicate(format: "%K == %@", #keyPath(CDRemovedChat.identifier), accountId.toHex())
    }

    static func devicesCreatedAtOrAfter(_ date: Date) -> NSPredicate {
        NSPredicate(
            format: "%K >= %@",
            #keyPath(CDLocalDevice.createdAt),
            date as NSDate
        )
    }

    static func messagesModifiedAfter(_ timestamp: UInt64) -> NSPredicate {
        messagesModified(.after, timestamp)
    }

    /// Rows stamped in the checkpoint's own millisecond are sent again rather than lost; applying is idempotent.
    static func messagesModifiedAtOrAfter(_ timestamp: UInt64) -> NSPredicate {
        messagesModified(.atOrAfter, timestamp)
    }

    static func syncableMessagesForAcceptedContacts(
        since timestamp: UInt64?,
        ownSignKeyIds signKeyIds: Set<String>
    ) -> NSPredicate {
        let ownSignKeyPredicate = NSCompoundPredicate(orPredicateWithSubpredicates: [
            NSPredicate(
                format: "%K IN %@",
                #keyPath(CDChatMessage.chat.contact.ownSignKeyId),
                Array(signKeyIds)
            ),
            NSPredicate(
                format: "%K == nil",
                #keyPath(CDChatMessage.chat.contact.ownSignKeyId)
            )
        ])
        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            messagesForAcceptedContacts(since: timestamp),
            ownSignKeyPredicate
        ])
    }
}

private extension NSPredicate {
    enum ModificationBound {
        case after
        case atOrAfter

        var operatorType: NSComparisonPredicate.Operator {
            switch self {
            case .after: .greaterThan
            case .atOrAfter: .greaterThanOrEqualTo
            }
        }

        func predicate(_ keyPath: String, _ value: Int64) -> NSPredicate {
            NSComparisonPredicate(
                leftExpression: NSExpression(forKeyPath: keyPath),
                rightExpression: NSExpression(forConstantValue: value),
                modifier: .direct,
                type: operatorType,
                options: []
            )
        }
    }

    /// Rows saved before `modifiedAt` existed have it nil or 0 and are compared by `timestamp` instead.
    static func messagesModified(_ bound: ModificationBound, _ timestamp: UInt64) -> NSPredicate {
        let rawTimestamp = Int64(bitPattern: timestamp)
        let modifiedAt = #keyPath(CDChatMessage.modifiedAt)
        let legacyRow = NSCompoundPredicate(orPredicateWithSubpredicates: [
            NSPredicate(format: "%K == nil", modifiedAt),
            NSPredicate(format: "%K == 0", modifiedAt)
        ])

        return NSCompoundPredicate(orPredicateWithSubpredicates: [
            bound.predicate(modifiedAt, rawTimestamp),
            NSCompoundPredicate(andPredicateWithSubpredicates: [
                legacyRow,
                bound.predicate(#keyPath(CDChatMessage.timestamp), rawTimestamp)
            ])
        ])
    }
}

private extension NSPredicate {
    // Include old messages for contacts that became accepted after the checkpoint.
    static func messagesForAcceptedContacts(since timestamp: UInt64?) -> NSPredicate {
        let acceptedContact = NSPredicate(
            format: "%K == nil",
            #keyPath(CDChatMessage.chat.contact.chatRequest)
        )

        guard let timestamp else {
            return acceptedContact
        }

        let messageAddedAfter = messagesModifiedAtOrAfter(timestamp)
        let contactAcceptedAfter = NSPredicate(
            format: "%K >= %@",
            #keyPath(CDChatMessage.chat.contact.acceptedAt),
            Date.fromChatTimestamp(timestamp) as NSDate
        )

        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            acceptedContact,
            NSCompoundPredicate(orPredicateWithSubpredicates: [
                messageAddedAfter,
                contactAcceptedAfter
            ])
        ])
    }
}
