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

    @Test func onlyAReadyWindowCanBeEmptyOrSetTheUnreadAnchor() async throws {
        let metadata = MessageListMetadata(
            chatMetadata: ChatMetadata(
                chatId: ref.chatId,
                peerMetadata: Chat.PeerMetadata(
                    name: "Room",
                    icon: .product(domain: try ProductId(ref.productId)),
                    input: .empty,
                    moreActions: []
                ),
                state: .created,
                peerSeenOrder: 0,
                roomPlaceholder: "Empty"
            ),
            myUsername: "user"
        )
        let state = ChatInteractorState()
        for readiness in [NativeProductRoomReadiness.loading, .unavailable, .ready] {
            let window = NativeProductRoomWindow(messages: [], older: .end, newer: .end, readiness: readiness)
            let feed = ChatFeed(window: window, ref: ref)
            let placeholder = metadata.placeholder(showsMessages: false, isReady: feed.isReady)
            #expect(placeholder == (readiness == .ready ? "Empty" : nil))
            if readiness != .ready {
                _ = await state.onMessagesUpdate(feed.messages, keptByProduct: true, isReady: feed.isReady)
            }
        }
        let cached = shown(message("cached", from: "contact", status: .delivered), unread: true)
        let loading = NativeProductRoomWindow(messages: [cached], older: .loading, newer: .end, readiness: .loading)
        let feed = ChatFeed(window: loading, ref: ref)
        let provisional = await state.onMessagesUpdate(feed.messages, keptByProduct: true, isReady: feed.isReady)
        #expect(provisional.initiallyUnreadMessage == nil)
        let first = shown(message("first", from: "contact", status: .delivered), unread: true)
        let ready = NativeProductRoomWindow(messages: [first, cached], older: .end, newer: .end, readiness: .ready)
        let page = ChatFeed(window: ready, ref: ref)
        let model = await state.onMessagesUpdate(page.messages, keptByProduct: true, isReady: page.isReady)
        #expect(model.initiallyUnreadMessage == "first")
    }

    @Test func anUnseenReactionTargetsItsReadMessageUntilTheUserSeesIt() async {
        var reacted = message("mine", from: productUserParticipantId, status: .sent)
        reacted.reactions = [ChatReactionSummary(emoji: "👍", count: 1, reactedByUser: false, unseen: true)]
        let window = NativeProductRoomWindow(
            messages: [shown(reacted, unread: false)], older: .end, newer: .end, readiness: .ready
        )
        let feed = ChatFeed(window: window, ref: ref)
        let state = ChatInteractorState()
        func update() async -> MessageListModel {
            await state.onMessagesUpdate(
                feed.messages,
                keptByProduct: true,
                unseenReactionTargets: feed.unseenReactionTargets
            )
        }
        let initial = await update()
        #expect(initial.oldestNewReactionTargetMessageId == "mine")
        _ = await state.markAsSeen(messageIds: ["mine"], shown: true, seenPerMessage: true)
        let repeated = await update()
        #expect(repeated.oldestNewReactionTargetMessageId == nil)
    }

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

    @Test func aReplyWhoseMessageIsOutsideTheWindowQuotesWhatTheProductGave() {
        let feed = ChatFeed(window: quotingWindow, ref: ref)

        let quoted = feed.replyPreviews.mapValues { Drawn(id: $0.messageId, status: $0.status, content: $0.content) }
        #expect(quoted == [
            "c0": Drawn(id: "c0", status: .incoming(.seen), content: .text("the first message")),
            "u0": Drawn(id: "u0", status: .outgoing(.sent), content: .text("my first message"))
        ])
    }

    @Test func aQuoteShowsTheWindowFirstThenTheProductsQuoteThenThatTheMessageIsGone() async throws {
        let feed = ChatFeed(window: quotingWindow, ref: ref)

        let model = await ChatInteractorState().onMessagesUpdate(
            feed.messages,
            paging: feed.paging,
            replyPreviews: feed.replyPreviews,
            keptByProduct: feed.keptByProduct
        )

        let inWindow = try #require(model.getMessage(by: "c1"))
        let outside = try #require(feed.replyPreviews["c0"])
        #expect(model.quote(of: "c1") == .message(inWindow))
        #expect(model.quote(of: "c0") == .message(outside))
        #expect(model.quote(of: "c9") == .unavailable)
    }

    @Test func aRoomTheHostStoresQuotesNothingItDoesNotHold() async {
        let model = await ChatInteractorState().onMessagesUpdate([], paging: .complete)

        #expect(model.quote(of: "c9") == nil)
    }

    @Test func aProductRoomWhoseWindowHoldsEveryMessageStillSaysAGoneMessageIsUnavailable() async {
        let window = NativeProductRoomWindow(
            messages: [shown(message("c3", from: "contact", status: .delivered, replyTo: "c9"), unread: false)],
            older: .end,
            newer: .end,
            readiness: .ready
        )
        let feed = ChatFeed(window: window, ref: ref)

        let model = await ChatInteractorState().onMessagesUpdate(
            feed.messages,
            paging: feed.paging,
            keptByProduct: feed.keptByProduct
        )

        #expect(feed.paging == .complete)
        #expect(model.quote(of: "c9") == .unavailable)
    }

    @Test func theUserDeletesOnlyTheirOwnMessagesAndOnlyWhereTheProductKeepsThem() {
        let actions = { (status: Chat.LocalMessage.Status, keptByProduct: Bool) in
            ChatMessageBubbleAction.textMessageActions(
                for: status,
                input: .inputField(.init(canPay: false, canAttachFile: false)),
                isEdited: false,
                deletesUserMessages: keptByProduct
            )
            .contains(.delete)
        }

        #expect(actions(.outgoing(.sent), true))
        #expect(!actions(.outgoing(.new), true))
        #expect(!actions(.incoming(.seen), true))
        #expect(!actions(.outgoing(.sent), false))
    }

    @Test func aRefusalTellsTheReasonOfTheProductOrWhatItRefused() async throws {
        let screen = ProductKeptScreen()
        #expect(screen.show(keptRoom(FakeProductRoom()), reservation: screen.reserve()))
        let notices = screen.refusalNotices()
        let context = try #require(screen.actionContext())

        screen.report(.done, of: .message, in: context)
        screen.report(.unknown, of: .message, in: context)
        screen.report(.refused(reason: "No links, please."), of: .message, in: context)
        screen.report(.refused(reason: nil), of: .edit, in: context)

        var iterator = notices.makeAsyncIterator()
        let first = await iterator.next()
        let second = await iterator.next()
        #expect([first, second] == ["No links, please.", String(localized: .ChatExtension.refusedEdit)])
    }

    @Test func aScreenThatStopsListeningLeavesTheNextOneItsRefusals() async throws {
        let screen = ProductKeptScreen()
        #expect(screen.show(keptRoom(FakeProductRoom()), reservation: screen.reserve()))
        let earlier = screen.refusalNotices()
        let later = screen.refusalNotices()
        let listening = Task {
            for await _ in earlier {}
        }
        listening.cancel()
        await listening.value
        let context = try #require(screen.actionContext())

        screen.report(.refused(reason: "Too fast."), of: .message, in: context)

        #expect(await firstNotice(of: later) == "Too fast.")
    }

    @Test func aRefusalReachesOnlyTheScreenThatListenedWhenTheUserActed() async throws {
        let screen = ProductKeptScreen()
        #expect(screen.show(keptRoom(FakeProductRoom()), reservation: screen.reserve()))
        let closed = screen.refusalNotices()
        let acted = try #require(screen.actionContext())
        let listening = Task {
            for await _ in closed {}
        }
        listening.cancel()
        await listening.value
        let reopened = screen.refusalNotices()

        screen.report(.refused(reason: "Too late."), of: .message, in: acted)
        let current = try #require(screen.actionContext())
        screen.report(.refused(reason: "Now."), of: .message, in: current)

        #expect(await firstNotice(of: reopened) == "Now.")
    }

    @Test func aRefusalThatAnswersAfterTheRoomOpenedAgainShowsNothing() async throws {
        let screen = ProductKeptScreen()
        let first = FakeProductRoom()
        #expect(screen.show(keptRoom(first), reservation: screen.reserve()))
        let notices = screen.refusalNotices()
        let acted = try #require(screen.actionContext())
        let acting = Task { await acted.room.toggleReaction(messageId: "c1", emoji: "👍") }

        // The room closes while the product decides, and the screen opens it again.
        screen.hide(acted.room)
        #expect(screen.show(keptRoom(FakeProductRoom()), reservation: screen.reserve()))
        first.answer(.refused(reason: "Too late."))
        screen.report(await acting.value, of: .reaction, in: acted)
        let current = try #require(screen.actionContext())
        screen.report(.refused(reason: "Now."), of: .reaction, in: current)

        #expect(await firstNotice(of: notices) == "Now.")
    }

    @Test func aMissingQuoteRestoresOnlyTheDraftOfTheScreenThatSentIt() throws {
        let screen = ProductKeptScreen()
        let handle = FakeProductRoom()
        let room = keptRoom(handle)
        #expect(screen.show(room, reservation: screen.reserve()))
        let context = try #require(screen.actionContext())
        do {
            try screen.requireTaken(.quoteUnavailable, in: context)
            Issue.record("A missing quote must return the draft to the composer")
        } catch ProductRoomStoreError.unknownMessage {}
        #expect(room.canFollowSource)
        handle.retired = true
        #expect(!room.canFollowSource)
        screen.hide(room)
        #expect(screen.show(keptRoom(FakeProductRoom()), reservation: screen.reserve()))
        try screen.requireTaken(.quoteUnavailable, in: context)
    }

    /// A refusal gives the text back without a second notice, an unknown outcome must not read as sent or as refused,
    /// and a screen that opened the room again gets neither.
    @Test func onlyTheSendingScreenLearnsTheTextWasRefusedOrMayHaveArrived() throws {
        let screen = ProductKeptScreen()
        let room = keptRoom(FakeProductRoom())
        #expect(screen.show(room, reservation: screen.reserve()))
        let context = try #require(screen.actionContext())

        try screen.requireTaken(.done, in: context)
        #expect(throws: ProductRoomStoreError.refused) { try screen.requireTaken(.refused(reason: nil), in: context) }
        #expect(throws: ProductRoomStoreError.outcomeUnknown) { try screen.requireTaken(.unknown, in: context) }

        screen.hide(room)
        #expect(screen.show(keptRoom(FakeProductRoom()), reservation: screen.reserve()))
        try screen.requireTaken(.refused(reason: nil), in: context)
        try screen.requireTaken(.unknown, in: context)
    }

    private func keptRoom(_ handle: NativeProductRoom) -> ProductKeptRoom {
        let (windows, continuation) = AsyncStream.makeStream(of: NativeProductRoomWindow.self)
        return ProductKeptRoom(ref: ref, handle: handle, windows: windows, continuation: continuation)
    }

    /// A window with a reply to a message of the window, replies to messages outside it that the product quoted,
    /// and a reply to a message the product no longer has. A quote of a message in the window is not used.
    private var quotingWindow: NativeProductRoomWindow {
        NativeProductRoomWindow(
            messages: [
                shown(message("c1", from: "contact", status: .delivered), unread: false),
                shown(
                    message("u1", from: productUserParticipantId, status: .sent, replyTo: "c1", quoting: "stale"),
                    unread: false
                ),
                shown(
                    message(
                        "u2",
                        from: productUserParticipantId,
                        status: .sent,
                        replyTo: "c0",
                        quoting: "the first message",
                        by: "contact"
                    ),
                    unread: false
                ),
                shown(
                    message("c2", from: "contact", status: .delivered, replyTo: "u0", quoting: "my first message"),
                    unread: false
                ),
                shown(message("c3", from: "contact", status: .delivered, replyTo: "c9"), unread: false)
            ],
            older: .more,
            newer: .end,
            readiness: .ready
        )
    }
}

/// A product room whose actions wait for the answer the test gives.
private final class FakeProductRoom: NativeProductRoom, @unchecked Sendable {
    private let answers: AsyncStream<NativeProductRoomActionOutcome>
    private let answering: AsyncStream<NativeProductRoomActionOutcome>.Continuation

    init() {
        let (answers, answering) = AsyncStream.makeStream(of: NativeProductRoomActionOutcome.self)
        self.answers = answers
        self.answering = answering
        super.init(noHandle: .init())
    }

    required init(unsafeFromHandle _: UInt64) { fatalError("Test room") }

    func answer(_ outcome: NativeProductRoomActionOutcome) {
        answering.yield(outcome)
    }

    override func closeRoom() {}

    var retired = false
    override func ownerChanged() -> Bool { retired }

    override func toggleReaction(messageId _: String, emoji _: String) async -> NativeProductRoomActionOutcome {
        var iterator = answers.makeAsyncIterator()
        return await iterator.next() ?? .unknown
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

/// A text message, replying to `replyTo` with the quote `quoting` of a message by `quotedParticipantId` when given.
private func message(
    _ messageId: String,
    from participantId: String,
    status: ChatMessageStatus,
    replyTo: String? = nil,
    quoting quote: String? = nil,
    by quotedParticipantId: String = productUserParticipantId
) -> ChatMessage {
    let preview = quote.map { text in
        ChatReplyPreview(origin: ChatMessageOrigin(participantId: quotedParticipantId), body: .text(text: text))
    }
    return ChatMessage(
        messageId: messageId,
        origin: ChatMessageOrigin(participantId: participantId),
        timestamp: 1,
        body: .text(text: messageId),
        status: status,
        reply: replyTo.map { ChatReply(messageId: $0, preview: preview) },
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
