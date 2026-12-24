import Coinage
import Operation_iOS

@testable import polkadot_app

struct StubMessageFactory: LocalMessageCreatingOperationMaking {
    func createTransfer(
        to _: Chat.Id,
        memo _: TransferMemo,
        messageId _: Chat.MessageId
    ) -> BaseOperation<Void> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func transferMessage(
        to chatId: Chat.Id,
        memo _: TransferMemo,
        messageId: Chat.MessageId
    ) -> Chat.LocalMessage {
        Chat.LocalMessage.newMessage(to: chatId, content: .text("memo"), messageId: messageId)
    }

    func createReplyMessageOperation(
        to _: Chat.Id,
        text _: String,
        replyToMessageId _: String
    ) -> BaseOperation<Void> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func send(content _: Chat.LocalMessage.Content, to _: Chat.Id) async throws {
        fatalError("Not used by ContactChatSubmitter")
    }
}
