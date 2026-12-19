import Foundation

enum ChatMessageBubbleAction: Equatable {
    case reply
    case edit
    case copy
    case reaction
    case edited
    case delete
    /// Sends a message of the user that failed again, under its id.
    case retry
    /// Sends the text of a message of the user that failed again, as a new message.
    case sendAgain
    /// Drops a message of the user that failed.
    case discard
}

/// What the user can do with a message of theirs that cannot reach the product. They can always discard it.
struct ChatFailedSend: Equatable {
    /// Sending it again under its id can succeed.
    let canRetry: Bool
    /// The room changed before the product had it: only its text can go again, as a new message.
    let canSendAgain: Bool
}

extension ChatMessageBubbleAction {
    /// In a room whose product keeps its messages, the user can delete a message the user wrote.
    static func textMessageActions(
        for status: Chat.LocalMessage.Status,
        input: Chat.PeerMetadataInput,
        isEdited: Bool,
        failedSend: ChatFailedSend? = nil,
        deletesUserMessages: Bool = false
    ) -> [ChatMessageBubbleAction] {
        if let failedSend {
            return failedSendActions(failedSend)
        }

        var actions: [ChatMessageBubbleAction] = []

        if input.isInputField {
            actions.append(.reply)
            actions.append(.reaction)
        }

        actions.append(.copy)

        if status.isOutgoing, input.isInputField {
            actions.append(.edit)
        }

        if isEdited {
            actions.append(.edited)
        }

        if status.isOutgoing, status != .outgoing(.new), deletesUserMessages {
            actions.append(.delete)
        }

        return actions
    }

    /// The product may not have the message, so it takes no reply, reaction or edit.
    private static func failedSendActions(_ failedSend: ChatFailedSend) -> [ChatMessageBubbleAction] {
        var actions: [ChatMessageBubbleAction] = [.copy]
        if failedSend.canRetry {
            actions.append(.retry)
        }
        if failedSend.canSendAgain {
            actions.append(.sendAgain)
        }
        actions.append(.discard)
        return actions
    }
}
