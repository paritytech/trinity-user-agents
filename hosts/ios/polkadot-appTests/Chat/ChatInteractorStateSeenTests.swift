import Foundation
import Testing

@testable import polkadot_app

@Suite("Chat messages marked seen")
struct ChatInteractorStateSeenTests {
    private let contactId = Data(repeating: 0x01, count: 32)

    @Test("a product room marks only the message the screen showed")
    func productRoomMarksExactlyTheVisibleMessage() async {
        // The product hears a seen mark for each message the store marks, so an earlier message the user
        // scrolled past unseen must stay unread.
        let state = ChatInteractorState()
        _ = await state.onMessagesUpdate([incoming("first"), incoming("second")])

        let marked = await state.markAsSeen(messageIds: ["second"], includingEarlier: false)

        #expect(marked == ["second"])
    }

    @Test("a person chat marks every earlier message with the newest one it showed")
    func personChatMarksEveryEarlierMessage() async {
        let state = ChatInteractorState()
        _ = await state.onMessagesUpdate([incoming("first"), incoming("second")])

        let marked = await state.markAsSeen(messageIds: ["second"], includingEarlier: true)

        #expect(marked == ["first", "second"])
    }

    @Test("a message is marked seen once")
    func messageIsMarkedOnce() async {
        let state = ChatInteractorState()
        _ = await state.onMessagesUpdate([incoming("first"), incoming("second")])

        let first = await state.markAsSeen(messageIds: ["first"], includingEarlier: false)
        let again = await state.markAsSeen(messageIds: ["first", "second"], includingEarlier: false)

        #expect(first == ["first"])
        #expect(again == ["second"])
    }
}

private extension ChatInteractorStateSeenTests {
    func incoming(_ id: Chat.MessageId) -> Chat.LocalMessage {
        Chat.LocalMessage(
            messageId: id,
            chatId: .person(contactId),
            origin: .contact(contactId),
            creationSource: .localDevice,
            status: .incoming(.new),
            timestamp: Date().toChatTimestamp(),
            content: .text(id),
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )
    }
}
