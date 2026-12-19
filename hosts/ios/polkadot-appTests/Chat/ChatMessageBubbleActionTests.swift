import Testing
@testable import polkadot_app

/// The menu of a message of the user that cannot reach the product offers what can help, and nothing that needs
/// the product to have the message.
@Suite("Failed send menu")
struct ChatMessageBubbleActionTests {
    private let input = Chat.PeerMetadataInput.inputField(.init(canPay: false, canAttachFile: false))

    @Test func aMessageOnItsWayKeepsTheUsualActions() {
        let actions = ChatMessageBubbleAction.textMessageActions(
            for: .outgoing(.new),
            input: input,
            isEdited: false
        )

        #expect(actions == [.reply, .reaction, .copy, .edit])
    }

    @Test func aFailedMessageOffersOnlyWhatCanHelp() {
        let actions = { (failedSend: ChatFailedSend) in
            ChatMessageBubbleAction.textMessageActions(
                for: .outgoing(.failed),
                input: input,
                isEdited: true,
                failedSend: failedSend
            )
        }

        #expect(actions(ChatFailedSend(canRetry: true, canSendAgain: false)) == [.copy, .retry, .discard])
        #expect(actions(ChatFailedSend(canRetry: false, canSendAgain: true)) == [.copy, .sendAgain, .discard])
        #expect(actions(ChatFailedSend(canRetry: false, canSendAgain: false)) == [.copy, .discard])
    }
}
