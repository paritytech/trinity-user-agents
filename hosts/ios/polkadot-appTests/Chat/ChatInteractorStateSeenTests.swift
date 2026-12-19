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

        let marked = await state.markAsSeen(messageIds: ["second"], shown: true, seenPerMessage: true)

        #expect(marked == ["second"])
    }

    @Test("a person chat marks every earlier message with the newest one it showed")
    func personChatMarksEveryEarlierMessage() async {
        let state = ChatInteractorState()
        _ = await state.onMessagesUpdate([incoming("first"), incoming("second")])

        let marked = await state.markAsSeen(messageIds: ["second"], shown: true, seenPerMessage: false)

        #expect(marked == ["first", "second"])
    }

    @Test("a message is marked seen once")
    func messageIsMarkedOnce() async {
        let state = ChatInteractorState()
        _ = await state.onMessagesUpdate([incoming("first"), incoming("second")])

        let first = await state.markAsSeen(messageIds: ["first"], shown: true, seenPerMessage: true)
        let again = await state.markAsSeen(messageIds: ["first", "second"], shown: true, seenPerMessage: true)

        #expect(first == ["first"])
        #expect(again == ["second"])
    }

    @Test("a product room leaves a message the screen did not show unread")
    func productRoomLeavesUnshownMessageUnread() async {
        // A message the screen cannot draw, or one the user scrolled past to the newest, is not a message the
        // user saw. Marking it would tell the product it was read.
        let state = ChatInteractorState()
        _ = await state.onMessagesUpdate([incoming("first"), incoming("second")])

        let unshown = await state.markAsSeen(messageIds: ["first", "second"], shown: false, seenPerMessage: true)
        let shown = await state.markAsSeen(messageIds: ["first"], shown: true, seenPerMessage: true)

        #expect(unshown == [])
        #expect(shown == ["first"])
    }

    @Test("a person chat marks messages the screen did not show")
    func personChatMarksUnshownMessages() async {
        // Its peer hears one seen mark for the newest message, so scrolling to the newest and messages the
        // screen cannot draw still clear the unread count.
        let state = ChatInteractorState()
        _ = await state.onMessagesUpdate([incoming("first"), incoming("second")])

        let marked = await state.markAsSeen(messageIds: ["second"], shown: false, seenPerMessage: false)

        #expect(marked == ["first", "second"])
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
