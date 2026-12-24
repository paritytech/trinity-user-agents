import Foundation
import SubstrateSdk

extension NSPredicate {
    static func localMessages(from chatId: Chat.Id) -> NSPredicate {
        NSPredicate(
            format: "%K == %@",
            #keyPath(CDChatMessage.chat.identifier),
            chatId.rawRepresentation
        )
    }

    static func messages(in chat: CDChat) -> NSPredicate {
        NSPredicate(format: "%K == %@", #keyPath(CDChatMessage.chat), chat)
    }

    static func messages(withIds ids: [String]) -> NSPredicate {
        NSPredicate(
            format: "%K IN %@",
            #keyPath(CDChatMessage.messageId),
            ids
        )
    }

    static func newOutgoingRemoteMessages() -> NSPredicate {
        let statusPredicate = byStatus(Chat.LocalMessage.Status.outgoing(.new))
        let chatTypePredicate = messageByChatType(.person)

        return NSCompoundPredicate(andPredicateWithSubpredicates: [statusPredicate, chatTypePredicate])
    }

    static func newLocalDeviceOutgoingRemoteRichTextMessages() -> NSPredicate {
        let statusPredicate = byStatus(Chat.LocalMessage.Status.outgoing(.new))
        let chatTypePredicate = messageByChatType(.person)
        let contentTypePredicate = messageByContentType(.richText)
        let creationSourcePredicate = byCreationSource(.localDevice)

        let predicates = [
            statusPredicate,
            chatTypePredicate,
            contentTypePredicate,
            creationSourcePredicate
        ]

        return NSCompoundPredicate(andPredicateWithSubpredicates: predicates)
    }

    static func localDeviceChatAcceptances() -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [
            messageByContentType(.multiChatAccepted),
            messageByChatType(.person),
            byCreationSource(.localDevice)
        ])
    }

    static func newLocalDeviceChatAcceptances() -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [
            localDeviceChatAcceptances(),
            byStatus(Chat.LocalMessage.Status.outgoing(.new))
        ])
    }

    static func incomingCoinageSendMessages() -> NSPredicate {
        let incomingNewPredicate = byStatus(Chat.LocalMessage.Status.incoming(.new))
        let incomingSeenPredicate = byStatus(Chat.LocalMessage.Status.incoming(.seen))
        let statusPredicate = NSCompoundPredicate(orPredicateWithSubpredicates: [
            incomingNewPredicate,
            incomingSeenPredicate
        ])

        let chatTypePredicate = messageByChatType(.person)
        let contentTypePredicate = messageByContentType(.coinageSend)

        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            statusPredicate,
            chatTypePredicate,
            contentTypePredicate,
            withoutTerminalTransferState(
                #keyPath(CDChatMessage.incomingTransferState),
                terminal: IncomingTransferState.Status.terminalRawValues
            )
        ])
    }

    static func outgoingCoinageSendMessages() -> NSPredicate {
        let outgoingNewPredicate = byStatus(Chat.LocalMessage.Status.outgoing(.new))
        let outgoingSentPredicate = byStatus(Chat.LocalMessage.Status.outgoing(.sent))
        let outgoingDeliveredPredicate = byStatus(Chat.LocalMessage.Status.outgoing(.delivered))
        let statusPredicate = NSCompoundPredicate(orPredicateWithSubpredicates: [
            outgoingNewPredicate,
            outgoingSentPredicate,
            outgoingDeliveredPredicate
        ])

        let chatTypePredicate = messageByChatType(.person)
        let contentTypePredicate = messageByContentType(.coinageSend)
        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            statusPredicate,
            chatTypePredicate,
            contentTypePredicate,
            withoutTerminalTransferState(
                #keyPath(CDChatMessage.outgoingTransferState),
                terminal: OutgoingTransferState.Status.terminalRawValues
            )
        ])
    }

    static func incomingRemoteRichTextMessages() -> NSPredicate {
        let incomingNewPredicate = byStatus(Chat.LocalMessage.Status.incoming(.new))
        let incomingSeenPredicate = byStatus(Chat.LocalMessage.Status.incoming(.seen))
        let statusPredicate = NSCompoundPredicate(orPredicateWithSubpredicates: [
            incomingNewPredicate,
            incomingSeenPredicate
        ])

        let chatTypePredicate = messageByChatType(.person)
        let contentTypePredicate = messageByContentType(.richText)

        let predicates = [statusPredicate, chatTypePredicate, contentTypePredicate]

        return NSCompoundPredicate(andPredicateWithSubpredicates: predicates)
    }

    static func incomingCompactedMessages() -> NSPredicate {
        let incomingNewPredicate = byStatus(Chat.LocalMessage.Status.incoming(.new))
        let incomingSeenPredicate = byStatus(Chat.LocalMessage.Status.incoming(.seen))
        let statusPredicate = NSCompoundPredicate(orPredicateWithSubpredicates: [
            incomingNewPredicate,
            incomingSeenPredicate
        ])

        let chatTypePredicate = messageByChatType(.person)
        let contentTypePredicate = messageByContentType(.compactedMessages)
        let notExpandedPredicate = NSPredicate(
            format: "%K == NO",
            #keyPath(CDChatMessage.contentExpanded)
        )

        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            statusPredicate,
            chatTypePredicate,
            contentTypePredicate,
            notExpandedPredicate
        ])
    }

    static func newOutgoingChatRequestMessages() -> NSPredicate {
        let statusPredicate = byStatus(Chat.LocalMessage.Status.outgoing(.new))
        let chatTypePredicate = messageByChatType(.person)
        let contentTypePredicate = NSCompoundPredicate(orPredicateWithSubpredicates: [
            messageByContentType(.chatRequest),
            messageByContentType(.versionedChatRequest)
        ])

        let predicates = [statusPredicate, chatTypePredicate, contentTypePredicate]
        return NSCompoundPredicate(andPredicateWithSubpredicates: predicates)
    }

    static func newIncomingMessages(from chatId: Chat.Id) -> NSPredicate {
        let byStatus = byStatus(Chat.LocalMessage.Status.incoming(.new))
        let byContactId = localMessages(from: chatId)

        return NSCompoundPredicate(andPredicateWithSubpredicates: [byContactId, byStatus])
    }

    /// The acceptance is excluded: it stays new while its renewer keeps publishing it.
    static func newLocalDeviceMessages(to chatId: Chat.Id) -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [
            localMessages(from: chatId),
            byStatus(Chat.LocalMessage.Status.outgoing(.new)),
            byCreationSource(.localDevice),
            NSCompoundPredicate(notPredicateWithSubpredicate: messageByContentType(.multiChatAccepted))
        ])
    }

    /// Messages compacted into a blob are excluded: their delivery is tracked
    /// through the compacted parent, so they must not re-enter sync logic.
    /// The acceptance is excluded too: it is published on the identity route, so the session never lists it.
    static func sentLocalDeviceMessages(to chatId: Chat.Id) -> NSPredicate {
        let byStatus = byStatus(Chat.LocalMessage.Status.outgoing(.sent))
        let byContactId = localMessages(from: chatId)
        let byCreationSource = byCreationSource(.localDevice)
        let withoutCompaction = withoutCompaction()
        let withoutAcceptance = NSCompoundPredicate(
            notPredicateWithSubpredicate: messageByContentType(.multiChatAccepted)
        )

        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            byContactId,
            byStatus,
            byCreationSource,
            withoutCompaction,
            withoutAcceptance
        ])
    }

    static func withoutCompaction() -> NSPredicate {
        NSPredicate(
            format: "%K == nil",
            #keyPath(CDChatMessage.compactionId)
        )
    }

    static func byStatus(_ status: Chat.LocalMessage.Status) -> NSPredicate {
        NSPredicate(
            format: "%K == %d",
            #keyPath(CDChatMessage.status),
            status.rawValue
        )
    }

    static func byCreationSource(_ creationSource: Chat.LocalMessage.CreationSource) -> NSPredicate {
        NSPredicate(
            format: "%K == %d",
            #keyPath(CDChatMessage.creationSource),
            creationSource.rawValue
        )
    }

    static func messageByChatType(_ chatType: Chat.Id.ChatType) -> NSPredicate {
        NSPredicate(
            format: "%K == %d",
            #keyPath(CDChatMessage.chat.chatType),
            chatType.rawValue
        )
    }

    /// A terminal transfer (finalized claim or reclaim, failure) never re-enters the monitor; a best-head
    /// `claimed` or `reclaimed` and a payment returned to its sender still do.
    static func withoutTerminalTransferState(_ relationship: String, terminal: [Int16]) -> NSPredicate {
        NSPredicate(
            format: "%K == nil OR NOT (%K IN %@)",
            relationship,
            "\(relationship).status",
            terminal.map { NSNumber(value: $0) }
        )
    }

    static func messageByContentType(_ contentType: Chat.LocalMessage.Content.ContentType) -> NSPredicate {
        NSPredicate(
            format: "%K == %d",
            #keyPath(CDChatMessage.contentType),
            contentType.rawValue
        )
    }

    static func messageByContentKey(_ contentKey: String) -> NSPredicate {
        NSPredicate(
            format: "%K == %@",
            #keyPath(CDChatMessage.contentKey),
            contentKey
        )
    }

    static func chatMessage(with remoteMessageId: String) -> NSPredicate {
        NSPredicate(
            format: "%K == %@",
            #keyPath(CDChatMessage.messageId),
            remoteMessageId
        )
    }

    static func siblingGroupMessages(
        groupingId: String,
        excluding entity: CDChatMessage
    ) -> NSPredicate {
        NSPredicate(
            format: "%K == %@ AND SELF != %@",
            #keyPath(CDChatMessage.groupingId),
            groupingId,
            entity
        )
    }

    static func editHistory(for messageId: String) -> NSPredicate {
        let originalMessagePredicate = NSPredicate(
            format: "%K == %@",
            #keyPath(CDChatMessage.messageId),
            messageId
        )

        let editedContentType = Int16(Chat.LocalMessage.Content.ContentType.edited.rawValue)
        let editedMessagesPredicate = NSPredicate(
            format: "%K == %d AND %K == %@",
            #keyPath(CDChatMessage.contentType),
            editedContentType,
            #keyPath(CDChatMessage.contentKey),
            messageId
        )

        return NSCompoundPredicate(orPredicateWithSubpredicates: [originalMessagePredicate, editedMessagesPredicate])
    }

    static func messagesByCompactionId(_ compactionId: String) -> NSPredicate {
        NSPredicate(
            format: "%K == %@",
            #keyPath(CDChatMessage.compactionId),
            compactionId
        )
    }

    static func messagesByCompactionIds(_ compactionIds: Set<String>) -> NSPredicate {
        NSPredicate(
            format: "%K IN %@",
            #keyPath(CDChatMessage.compactionId),
            compactionIds
        )
    }

    static func lastSeenMessageCandidates(in chatId: Chat.Id) -> NSPredicate {
        let countedContentTypes = Chat.LocalMessage.Content.ContentType.allCases
            .filter(\.canBeLastSeenMessage)
            .map { Int16($0.rawValue) }

        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            localMessages(from: chatId),
            byStatus(Chat.LocalMessage.Status.incoming(.seen)),
            NSPredicate(format: "%K IN %@", #keyPath(CDChatMessage.contentType), countedContentTypes)
        ])
    }

    /// Only posted messages can be seen by the peer; new and failed ones never reached them.
    static func postedOutgoingMessages(in chatId: Chat.Id) -> NSPredicate {
        let outgoingStatuses: [Chat.LocalMessage.Status.OutgoingStatus] = [.sent, .delivered]
        let statusPredicate = NSCompoundPredicate(
            orPredicateWithSubpredicates: outgoingStatuses.map { byStatus(.outgoing($0)) }
        )

        return NSCompoundPredicate(andPredicateWithSubpredicates: [localMessages(from: chatId), statusPredicate])
    }

    static func postedOutgoingMessages(in chatId: Chat.Id, timestampAtOrBefore timestamp: Int64) -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [
            postedOutgoingMessages(in: chatId),
            timestampAtOrBefore(timestamp)
        ])
    }

    static func postedOutgoingMessages(in chatId: Chat.Id, orderAtOrBefore order: Int64) -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [postedOutgoingMessages(in: chatId), orderAtOrBefore(order)])
    }

    static func incomingMessages(in chatId: Chat.Id) -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [
            localMessages(from: chatId),
            NSCompoundPredicate(orPredicateWithSubpredicates: [
                byStatus(.incoming(.new)),
                byStatus(.incoming(.seen))
            ])
        ])
    }

    static func incomingMessages(in chatId: Chat.Id, timestampAtOrBefore timestamp: Int64) -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [
            incomingMessages(in: chatId),
            timestampAtOrBefore(timestamp)
        ])
    }

    static func incomingMessages(in chatId: Chat.Id, orderAtOrBefore order: Int64) -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [incomingMessages(in: chatId), orderAtOrBefore(order)])
    }

    static func reactionRows(in chat: CDChat) -> NSPredicate {
        let reactionTypes: [Chat.LocalMessage.Content.ContentType] = [.reacted, .reactionRemoved]

        let rawTypes = reactionTypes.map { Int16($0.rawValue) }

        return NSCompoundPredicate(andPredicateWithSubpredicates: [
            messages(in: chat),
            NSPredicate(format: "%K IN %@", #keyPath(CDChatMessage.contentType), rawTypes)
        ])
    }

    static func reactionRows(in chat: CDChat, targeting messageId: String) -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [
            reactionRows(in: chat),
            NSPredicate(format: "%K == %@", #keyPath(CDChatMessage.contentKey), messageId)
        ])
    }

    static func unindexedReactionRows(in chat: CDChat) -> NSPredicate {
        NSCompoundPredicate(andPredicateWithSubpredicates: [
            reactionRows(in: chat),
            NSPredicate(format: "%K == nil", #keyPath(CDChatMessage.contentKey))
        ])
    }

    private static func timestampAtOrBefore(_ timestamp: Int64) -> NSPredicate {
        NSPredicate(format: "%K <= %lld", #keyPath(CDChatMessage.timestamp), timestamp)
    }

    private static func orderAtOrBefore(_ order: Int64) -> NSPredicate {
        NSPredicate(format: "%K <= %lld", #keyPath(CDChatMessage.order), order)
    }
}
