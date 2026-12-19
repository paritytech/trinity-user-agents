import Foundation
import PolkadotUI
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The screen of a room whose product keeps its messages draws the core's window as it draws a room the host
/// stores, and tells the user only what the product refused.
@Suite("Product-kept room")
struct ProductKeptRoomTests {
    private let ref = ProductRoomRef(productId: "kept.dot", roomId: "conversation")

    @Test func theWindowShowsAsTheMessagesOfARoomTheHostStores() {
        let window = NativeProductRoomWindow(
            messages: [
                shown(message("c1", from: "contact", status: .delivered), unread: false),
                shown(message("u1", from: productUserParticipantId, status: .sent, replyTo: "c1"), unread: false),
                shown(message("c2", from: "contact", status: .delivered), unread: true)
            ],
            older: .more,
            newer: .end,
            readiness: .ready
        )

        let feed = ChatFeed(window: window, ref: ref)

        let drawn = feed.messages.map { Drawn(id: $0.messageId, status: $0.status, content: $0.content) }
        #expect(drawn == [
            Drawn(id: "c1", status: .incoming(.seen), content: .text("c1")),
            Drawn(
                id: "u1",
                status: .outgoing(.sent),
                content: .reply(.init(
                    messageId: "c1",
                    ownContent: ChatRemoteMessageContent.RichText(text: "u1", attachments: nil)
                ))
            ),
            Drawn(id: "c2", status: .incoming(.new), content: .text("c2"))
        ])
        #expect(feed.messages.map(\.order) == [1, 2, 3])
        #expect(feed.paging == ChatPagingState(older: .more, newer: .end))
    }

    @Test func anEditedMessageShowsItsTextAndTheEditMark() {
        var edited = message("c1", from: "contact", status: .delivered)
        edited.editedAt = 9
        let window = NativeProductRoomWindow(
            messages: [shown(edited, unread: false)],
            older: .end,
            newer: .end,
            readiness: .ready
        )

        let feed = ChatFeed(window: window, ref: ref)

        #expect(feed.messages.map(\.messageId) == ["c1", "c1/edit"])
        #expect(feed.messages.last?.timestamp == 9)
    }

    /// A message on its way and one that failed must look different, and a failed one must say what the user can
    /// do: only a message that gave up can go again under its id, and only a stale one as a new message.
    @Test func theOutboxShowsAMessageOnItsWayApartFromOneThatFailed() {
        let user = productUserParticipantId
        let window = NativeProductRoomWindow(
            messages: [
                shown(message("sending", from: user, status: .preparing), outbox: .sending),
                shown(
                    message("gave-up", from: user, status: .failed),
                    outbox: .failed(failure: .gaveUp, retryable: true)
                ),
                shown(
                    message("stale", from: user, status: .failed),
                    outbox: .failed(failure: .stale, retryable: false)
                ),
                shown(
                    message("refused", from: user, status: .failed),
                    outbox: .failed(failure: .refused(productReason: nil), retryable: false)
                )
            ],
            older: .end,
            newer: .end,
            readiness: .ready
        )

        let feed = ChatFeed(window: window, ref: ref)

        #expect(feed.messages.map(\.status) == [
            .outgoing(.new),
            .outgoing(.failed),
            .outgoing(.failed),
            .outgoing(.failed)
        ])
        #expect(feed.failedSends == [
            "gave-up": ChatFailedSend(canRetry: true, canSendAgain: false),
            "stale": ChatFailedSend(canRetry: false, canSendAgain: true),
            "refused": ChatFailedSend(canRetry: false, canSendAgain: false)
        ])
    }

    @Test func anotherParticipantsMessageNeverOffersOutboxActions() {
        let window = NativeProductRoomWindow(
            messages: [shown(
                message("peer", from: "peer", status: .failed),
                outbox: .failed(failure: .gaveUp, retryable: true)
            )],
            older: .end,
            newer: .end,
            readiness: .ready
        )

        #expect(ChatFeed(window: window, ref: ref).failedSends.isEmpty)
    }

    @Test func aFailedPageIsAskedAgainWhenTheUserScrollsThere() {
        let paging = ChatViewLayout.ViewModel.Paging(paging: ChatPagingState(older: .failed, newer: .loading))

        #expect(paging == ChatViewLayout.ViewModel.Paging(older: .more, newer: .loading))
    }

    @Test func aRefusalTellsTheReasonOfTheProductOrWhatItRefused() async {
        let screen = ProductKeptScreen()
        let notices = screen.refusalNotices()

        screen.report(.done, of: .message)
        screen.report(.unknown, of: .message)
        screen.report(.refused(reason: "No links, please."), of: .message)
        screen.report(.refused(reason: nil), of: .edit)

        var iterator = notices.makeAsyncIterator()
        let first = await iterator.next()
        let second = await iterator.next()
        #expect([first, second] == ["No links, please.", String(localized: .ChatExtension.refusedEdit)])
    }

    @Test func aScreenThatStopsListeningLeavesTheNextOneItsRefusals() async {
        let screen = ProductKeptScreen()
        let earlier = screen.refusalNotices()
        let later = screen.refusalNotices()
        let listening = Task {
            for await _ in earlier {}
        }
        listening.cancel()
        await listening.value

        screen.report(.refused(reason: "Too fast."), of: .message)

        #expect(await firstNotice(of: later) == "Too fast.")
    }
}

/// The first notice of `notices`, or nil when none comes within a second.
private func firstNotice(of notices: AsyncStream<String>) async -> String? {
    await withTaskGroup(of: String?.self) { group in
        group.addTask {
            var iterator = notices.makeAsyncIterator()
            return await iterator.next()
        }
        group.addTask {
            try? await Task.sleep(for: .seconds(1))
            return nil
        }
        let first = await group.next() ?? nil
        group.cancelAll()
        return first
    }
}

private struct Drawn: Equatable {
    let id: String
    let status: Chat.LocalMessage.Status
    let content: Chat.LocalMessage.Content
}

private func message(
    _ messageId: String,
    from participantId: String,
    status: ChatMessageStatus,
    replyTo: String? = nil
) -> ChatMessage {
    ChatMessage(
        messageId: messageId,
        origin: ChatMessageOrigin(participantId: participantId),
        timestamp: 1,
        body: .text(text: messageId),
        status: status,
        reply: replyTo.map { ChatReply(messageId: $0, preview: nil) },
        editedAt: nil,
        reactions: [],
        request: false
    )
}

private func shown(_ message: ChatMessage, unread: Bool) -> NativeProductRoomMessage {
    NativeProductRoomMessage(message: message, unread: unread, outbox: nil)
}

private func shown(_ message: ChatMessage, outbox: ChatOutboxStatus) -> NativeProductRoomMessage {
    NativeProductRoomMessage(message: message, unread: false, outbox: outbox)
}
