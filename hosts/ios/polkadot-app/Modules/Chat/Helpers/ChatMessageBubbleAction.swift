import Foundation

enum ChatMessageBubbleAction: Equatable {
    case reply
    case edit
    case copy
    case reaction
    case edited
    case delete
}

extension ChatMessageBubbleAction {
    /// In a room whose product keeps its messages, the user can delete a message the user wrote.
    static func textMessageActions(
        for status: Chat.LocalMessage.Status,
        input: Chat.PeerMetadataInput,
        isEdited: Bool,
        deletesUserMessages: Bool = false
    ) -> [ChatMessageBubbleAction] {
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

        if status.isOutgoing, deletesUserMessages {
            actions.append(.delete)
        }

        return actions
    }
}
