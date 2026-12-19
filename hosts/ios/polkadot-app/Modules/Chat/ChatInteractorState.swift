import Foundation
import Foundation_iOS

// return first unread message id when on messages update
// the first unread message id is set only once - needed for New Messages header
// a message can be marked as seen only once per session
// reaction and edits are marked as read when corresponding message is requested to be marked as read
actor ChatInteractorState {
    private var initiallyUnreadMessage: UncertainStorage<Chat.MessageId?> = .undefined
    private var newIncomingMessageIds: Set<Chat.MessageId> = []
    private var markedAsSeenMessageIds: Set<Chat.MessageId> = []
    private var reactionEventsByMessageId: [Chat.MessageId: Set<Chat.MessageId>] = [:]
    private var editsEventsByMessageId: [Chat.MessageId: Set<Chat.MessageId>] = [:]
    private var pendingReactionTargetMessageId: Chat.MessageId?
    private var seenReactionTargets: Set<Chat.MessageId> = []
    var model: MessageListModel?

    func onMessagesUpdate(
        _ messages: [Chat.LocalMessage],
        paging: ChatPagingState = .complete,
        failedSends: [Chat.MessageId: ChatFailedSend] = [:],
        replyPreviews: [Chat.MessageId: Chat.LocalMessage] = [:],
        keptByProduct: Bool = false,
        isReady: Bool = true,
        unseenReactionTargets: [Chat.MessageId] = []
    ) -> MessageListModel {
        let unreadMessages = findAllUnreadMessages(from: messages)
        let unreadMessageIds = unreadMessages.map(\.messageId)
        let unreadIndependentMessageIds = unreadMessages
            .filter(\.isIndependentMessageInChat)
            .map(\.messageId)

        newIncomingMessageIds = Set(unreadMessageIds)

        if isReady, case .undefined = initiallyUnreadMessage {
            initiallyUnreadMessage = .defined(unreadIndependentMessageIds.first)
        }

        // Find all target message IDs that are either unread themselves or have unread metadata (reactions/edits)
        let unreadTargetIds = Set(unreadMessages.map { resolveTargetMessageId(from: $0) })

        // firstUnreadMessageId should be the ID of the chronologically earliest visible message
        // that has any unread state (itself or its metadata).
        let firstUnreadMessage = messages.first { !$0.isSystem && unreadTargetIds.contains($0.messageId) }
        let firstUnreadMessageId = firstUnreadMessage?.messageId

        // Set reaction target when a new unread reaction appears, keep until target is marked as read
        if keptByProduct {
            seenReactionTargets.formIntersection(unseenReactionTargets)
            pendingReactionTargetMessageId = unseenReactionTargets.first { !seenReactionTargets.contains($0) }
        } else if let newTarget = findOldestNewReactionTargetMessageId(from: unreadMessages) {
            if pendingReactionTargetMessageId == nil {
                pendingReactionTargetMessageId = newTarget
            }
        }

        var model = prepareMessageListModel(
            from: messages,
            initiallyUnreadMessage: initiallyUnreadMessage.valueWhenDefined(else: nil),
            firstUnreadMessageId: firstUnreadMessageId,
            oldestNewReactionTargetMessageId: pendingReactionTargetMessageId,
            newMessagesCount: unreadIndependentMessageIds.count
        )
        model.paging = paging
        model.failedSends = failedSends
        model.replyPreviews = replyPreviews
        model.keptByProduct = keptByProduct
        model.isReady = isReady

        self.model = model
        reactionEventsByMessageId = buildReactionEventsByMessageId(from: messages)
        editsEventsByMessageId = buildEditEventsByMessageId(from: messages)

        return model
    }

    func reactionTargets(in visible: [Chat.MessageId]) -> Set<Chat.MessageId> {
        guard let model else { return [] }
        return Set(visible.filter { model.reactionsByMessageId[$0] != nil })
    }

    /// Finds all edits and reactions for the provided messages and returns Set of **Chat.MessageId**
    /// - Parameters:
    ///   - messageIds: Message identifiers to mark as read
    ///   - shown: Whether the screen showed the messages. It did not when the user scrolled to the newest message
    ///     or when it cannot draw them.
    ///   - seenPerMessage: Whether the chat tells its peer of each message the user saw, as a product room does.
    ///     Such a chat marks exactly the messages the screen showed, so its product never hears of one the user
    ///     did not see. A person chat, whose peer hears one seen mark for the newest message, marks every earlier
    ///     message too, shown or not.
    /// - Returns: all connected message ids (edits, reactions) that were marked as seen
    func markAsSeen(
        messageIds: [Chat.MessageId],
        shown: Bool,
        seenPerMessage: Bool
    ) -> Set<Chat.MessageId> {
        guard let model, shown || !seenPerMessage else {
            return []
        }

        let indices = messageIds.compactMap { model.messagesById[$0] }
        guard let maxIndex = indices.max() else {
            return []
        }

        let messagesToMark = seenPerMessage
            ? indices.map { model.allMessages[$0] }
            : Array(model.allMessages[0 ... maxIndex])

        let allMessageIds = messagesToMark.flatMap { message in
            let messageId = message.messageId
            return (reactionEventsByMessageId[messageId] ?? [])
                .union(editsEventsByMessageId[messageId] ?? [])
                .union([messageId])
        }
        .toSet()

        let messageIdsToMark = allMessageIds
            .intersection(newIncomingMessageIds)
            .filter {
                markedAsSeenMessageIds.insert($0).inserted
            }

        if let target = pendingReactionTargetMessageId, messageIds.contains(target) {
            if model.keptByProduct {
                seenReactionTargets.insert(target)
            }
            pendingReactionTargetMessageId = nil
        }
        return messageIdsToMark
    }
}

private extension ChatInteractorState {
    var calendar: Calendar {
        .current
    }

    func prepareMessageListModel(
        from messages: [Chat.LocalMessage],
        initiallyUnreadMessage: Chat.MessageId?,
        firstUnreadMessageId: Chat.MessageId?,
        oldestNewReactionTargetMessageId: Chat.MessageId?,
        newMessagesCount: Int
    ) -> MessageListModel {
        var messagesById = [Chat.MessageId: Int]()
        var layout = MessageSectionLayout()

        for (offset, message) in messages.enumerated() {
            messagesById[message.messageId] = offset

            let date = Date(timeIntervalSince1970: TimeInterval(message.timestamp) / 1_000)
            layout.append(message, day: calendar.startOfDay(for: date), section: makeSection(date: date))
        }

        let reactions = aggregateReactionsFromMessages(messages)
        let latestEdits = aggregateLatestEditsFromMessages(messages)

        return MessageListModel(
            allMessages: messages,
            messagesById: messagesById,
            orderedSections: layout.orderedSections,
            messagesBySection: layout.messagesBySection,
            outOfDayMessageIds: layout.outOfDayMessageIds,
            reactionsByMessageId: reactions,
            latestEditByMessageId: latestEdits,
            initiallyUnreadMessage: initiallyUnreadMessage,
            firstUnreadMessageId: firstUnreadMessageId,
            oldestNewReactionTargetMessageId: oldestNewReactionTargetMessageId,
            newMessageCount: newMessagesCount
        )
    }

    func makeSection(date: Date) -> MessageListSection {
        if calendar.isDateInToday(date) {
            .today
        } else if calendar.isDateInYesterday(date) {
            .yesterday
        } else {
            .other(date: calendar.startOfDay(for: date))
        }
    }

    func aggregateReactionsFromMessages(
        _ messages: [Chat.LocalMessage]
    ) -> [String: [Chat.MessageReactionAggregate]] {
        let currentUserOrigin = Chat.LocalMessage.Origin.user

        var aggregatedReactions: [String: [Chat.MessageReactionAggregate]] = [:]
        for message in messages where !message.reactions.isEmpty {
            let aggregates = Chat.MessageReactionAggregate.aggregate(
                reactions: message.reactions,
                currentUserOrigin: currentUserOrigin
            )
            aggregatedReactions[message.messageId] = aggregates
        }

        return aggregatedReactions
    }

    func aggregateLatestEditsFromMessages(
        _ messages: [Chat.LocalMessage]
    ) -> [String: Chat.EditedMessage] {
        var latestEdits: [String: Chat.EditedMessage] = [:]

        for message in messages {
            guard case let .edited(editedContent) = message.content else {
                continue
            }

            let edit = Chat.EditedMessage(
                messageId: editedContent.messageId,
                newContent: editedContent.newContent,
                origin: message.origin,
                chatId: message.chatId,
                timestamp: message.timestamp
            )

            // Keep the latest edit (highest timestamp) just to track that message was edited
            if let existingEdit = latestEdits[editedContent.messageId] {
                if edit.timestamp > existingEdit.timestamp {
                    latestEdits[editedContent.messageId] = edit
                }
            } else {
                latestEdits[editedContent.messageId] = edit
            }
        }

        return latestEdits
    }

    func findAllUnreadMessages(from messages: [Chat.LocalMessage]) -> [Chat.LocalMessage] {
        messages.filter { message in
            guard case .incoming(.new) = message.status else {
                return false
            }
            return true
        }
    }

    func resolveTargetMessageId(from message: Chat.LocalMessage) -> Chat.MessageId {
        switch message.content {
        case let .reacted(content):
            content.messageId
        case let .edited(content):
            content.messageId
        case let .reactionRemoved(content):
            content.messageId
        default:
            message.messageId
        }
    }

    func findOldestNewReactionTargetMessageId(from unreadMessages: [Chat.LocalMessage]) -> Chat.MessageId? {
        for message in unreadMessages {
            if case let .reacted(content) = message.content {
                return content.messageId
            }
        }
        return nil
    }

    func buildReactionEventsByMessageId(from messages: [Chat.LocalMessage]) -> [Chat.MessageId: Set<Chat.MessageId>] {
        messages.reduce(into: [:]) { accum, message in
            switch message.content {
            case let .reacted(content):
                accum[content.messageId] = accum[content.messageId, default: []].union([message.messageId])
            case let .reactionRemoved(content):
                accum[content.messageId] = accum[content.messageId, default: []].union([message.messageId])
            default:
                break
            }
        }
    }

    func buildEditEventsByMessageId(from messages: [Chat.LocalMessage]) -> [Chat.MessageId: Set<Chat.MessageId>] {
        messages.reduce(into: [:]) { accum, message in
            switch message.content {
            case let .edited(content):
                accum[content.messageId] = accum[content.messageId, default: []].union([message.messageId])
            default:
                break
            }
        }
    }
}

/// Sections follow arrival order and open only when the day moves forward. A message from an earlier day
/// folds into the current section, which keeps section identifiers unique for the diffable snapshot.
private struct MessageSectionLayout {
    private(set) var orderedSections: [MessageListSection] = []
    private(set) var messagesBySection: [MessageListSection: [Chat.LocalMessage]] = [:]
    private(set) var outOfDayMessageIds: Set<Chat.MessageId> = []
    private var current: (section: MessageListSection, day: Date)?

    mutating func append(_ message: Chat.LocalMessage, day: Date, section: MessageListSection) {
        if let current, day <= current.day {
            if day < current.day {
                outOfDayMessageIds.insert(message.messageId)
            }

            messagesBySection[current.section, default: []].append(message)
        } else {
            orderedSections.append(section)
            messagesBySection[section, default: []].append(message)
            current = (section, day)
        }
    }
}
