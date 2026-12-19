import Foundation
import Keystore_iOS
import os
import PolkadotUI
import Products
import Testing
import TrUAPIHost
import UIKitExt
@testable import polkadot_app

// MARK: - Helpers

private let chatProduct: ProductId = try! ProductId("test.dot")

private func makeRustRuntime(
    workers: StubWorkerRuntime,
    context: ProductWorkerContext = ProductWorkerContext()
) -> TrUAPIChatHandler {
    TrUAPIChatHandler(productId: chatProduct, runtimeProvider: workers, context: context)
}

/// Runs `body` and disposes `runtime` however it ends. A started handler
/// dropped without `dispose()` trips its deinit assertion, which takes the
/// whole test process down and hides the failure that threw.
private func disposing(_ runtime: TrUAPIChatHandler, _ body: () async throws -> Void) async throws {
    do {
        try await body()
    } catch {
        await runtime.dispose()
        throw error
    }
    await runtime.dispose()
}

/// A runtime whose worker already runs, which is what chat finds whenever
/// something else, a card on screen, got there first.
private func workersRunning(_ execution: MockProductExecution) -> StubWorkerRuntime {
    let workers = StubWorkerRuntime()
    workers.publish([chatProduct: execution])
    return workers
}

private func makeFooterDecoder(runtime: TrUAPIChatHandler) -> ProductMessageDecoder {
    ProductMessageDecoder(
        runtime: runtime,
        description: nil,
        resolveImage: WidgetImageResolver { _ in nil },
        logger: Logger.shared
    )
}

private func dockedCard(
    from decoder: ProductMessageDecoder,
    payload: Data = Data([1])
) throws -> ProductWidgetViewModel {
    let card = try #require(
        decoder.makeRoomFooterCard(roomId: "room", messageType: "register", payload: payload)
            as? ProductRoomFooterCardConfiguration
    )
    return try #require(card.nodeProvider as? ProductWidgetViewModel)
}

private extension ChatRendererOutput {
    var node: RendererNode {
        switch self {
        case let .native(node): node
        }
    }
}

// MARK: - Tests

struct ChatRuntimeTests {
    /// Chat is one holder of the product's worker, not its owner. A chat
    /// session that closed while a card still shows the same product must hand
    /// its reference back and leave the worker running; closing the execution
    /// here would take the card's face down with it.
    @Test func rustRuntimeReleasesTheWorkerInsteadOfClosingIt() async throws {
        let execution = MockProductExecution()
        let workers = workersRunning(execution)
        let runtime = makeRustRuntime(workers: workers)

        try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
        #expect(workers.references.acquired == [chatProduct])

        await runtime.dispose()
        await runtime.dispose()

        #expect(workers.references.released == [chatProduct])
        #expect(execution.closeCallCount == 0)
        #expect(execution.stopWsBridgeCallCount == 0)
    }

    /// Every product repository emission builds fresh bots, and the store keeps
    /// the existing one and drops the duplicate. The duplicate's runtime never
    /// started, but its dispose runs, and the chat surface it would clear is the
    /// one the live bot is bound to: the product stops receiving chat while its
    /// bot looks healthy.
    @Test func rustRuntimeDisposeLeavesAnotherRuntimesBindingAlone() async throws {
        let workers = workersRunning(MockProductExecution())
        let contexts = ProductWorkerContexts(presentationFallback: { nil })
        let live = makeRustRuntime(workers: workers, context: contexts.context(for: chatProduct))
        let duplicate = makeRustRuntime(workers: workers, context: contexts.context(for: chatProduct))

        try await live.start(messagingSupport: .init(bot: nil, context: nil))
        await duplicate.dispose()
        await duplicate.dispose()

        #expect(workers.references.releaseCounts == [0])
        #expect(contexts.context(for: chatProduct).chat.currentMessaging != nil)

        await live.dispose()
    }

    /// Chat keeps a batch of messages off the screen until every extension has
    /// taken it, so a send that waited for the worker would hide what the user
    /// typed for as long as the worker is cold, restarting or failing.
    @Test(.timeLimit(.minutes(1)))
    func chatTakesMessagesBeforeTheWorkerRunsAndDeliversThemInOrder() async throws {
        let workers = StubWorkerRuntime()
        let execution = MockProductExecution()
        let runtime = makeRustRuntime(workers: workers)

        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
            try await runtime.onUserMessage(text: "first", roomId: "room")
            try await runtime.onUserMessage(text: "second", roomId: "room")
            workers.publish([chatProduct: execution])

            let delivered = await execution.chatActions.stream.prefix(2)
                .reduce(into: [HostChatActionSubscribeItem]()) { $0.append($1) }
            #expect(delivered == ["first", "second"].map {
                HostChatActionSubscribeItem(roomId: "room", peer: "native", payload: .messagePosted(.text(text: $0)))
            })
        }
    }

    /// A disposed session has given back its claim and its chat surface. A
    /// message it still held must not reach the worker Pocket keeps running:
    /// the product would answer into a chat that is gone.
    @Test(.timeLimit(.minutes(1)))
    func closingChatDropsAPendingMessageWhilePocketStillHoldsTheWorker() async throws {
        let workers = StubWorkerRuntime()
        let pocket = try #require(workers.claimWorker(productId: chatProduct))
        defer { pocket.release() }
        let execution = MockProductExecution()
        let runtime = makeRustRuntime(workers: workers)
        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
            _ = await workers.executionsDelivered.first { _ in true }
            try await runtime.onUserMessage(text: "pending", roomId: "room")
            _ = await workers.executionsDelivered.first { _ in true }
        }

        #expect(workers.references.releaseCounts == [0, 1])
        // Not exact: the stub counts a cancelled observation again if it is
        // asked for one more state.
        #expect(workers.readinessObservations.cancelled >= 2)
        workers.publish([chatProduct: execution])
        await #expect(throws: CancellationError.self) {
            try await runtime.onUserMessage(text: "after close", roomId: "room")
        }
        #expect(execution.publishedChatActions.isEmpty)
    }

    /// The core refuses a message when its buffer is full or the worker has
    /// just stopped. That costs the one message: a delivery that ended there
    /// would leave the product deaf for the rest of the session.
    @Test(.timeLimit(.minutes(1)))
    func aMessageTheCoreRefusesDoesNotStopTheOnesAfterIt() async throws {
        let execution = MockProductExecution()
        execution.chatActionErrors = [ProductRuntimeError.Closed]
        let runtime = makeRustRuntime(workers: workersRunning(execution))

        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
            try await runtime.onUserMessage(text: "refused", roomId: "room")
            try await runtime.onUserMessage(text: "next", roomId: "room")

            let delivered = await execution.chatActions.stream.first { _ in true }
            #expect(delivered == HostChatActionSubscribeItem(
                roomId: "room", peer: "native", payload: .messagePosted(.text(text: "next"))
            ))
        }
    }

    /// A chat screen that goes away mid-batch does not record the batch's
    /// messages as processed and offers them again the next time it opens, so
    /// taking one from the cancelled batch would deliver it twice.
    @Test(.timeLimit(.minutes(1)))
    func aSendFromACancelledTaskIsRefused() async throws {
        let execution = MockProductExecution()
        let runtime = makeRustRuntime(workers: workersRunning(execution))

        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
            let leftScreen = Task {
                withUnsafeCurrentTask { $0?.cancel() }
                try await runtime.onUserMessage(text: "cancelled", roomId: "room")
            }
            await #expect(throws: CancellationError.self) { try await leftScreen.value }
            try await runtime.onUserMessage(text: "later", roomId: "room")

            let delivered = await execution.chatActions.stream.first { _ in true }
            #expect(delivered == HostChatActionSubscribeItem(
                roomId: "room", peer: "native", payload: .messagePosted(.text(text: "later"))
            ))
        }
    }

    /// `ProductBot` downgrades this one to a debug log, so it has to stay distinct
    /// from a real failure.
    @Test func chatCannotSendBeforeStartingEvenWhenTheWorkerIsRunning() async {
        let execution = MockProductExecution()
        let runtime = makeRustRuntime(workers: workersRunning(execution))

        await #expect(throws: TrUAPIChatHandler.ChatSeamError.notStarted) {
            try await runtime.onUserMessage(text: "hi", roomId: "room")
        }
        #expect(execution.publishedChatActions.isEmpty)

        await runtime.dispose()
    }

    @Test(.timeLimit(.minutes(1)))
    func aMessageRecoversWhenOpeningItsRenderFails() async throws {
        let execution = MockProductExecution()
        execution.renderErrors = [ProductRuntimeError.Closed]
        execution.renderNodes = [.string(text: "recovered")]
        let runtime = makeRustRuntime(workers: workersRunning(execution))

        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
            let stream = await runtime.renderMessage(
                roomId: "room", messageId: "m1", messageType: "t", messageData: Data()
            )
            var outputs = stream.makeAsyncIterator()
            #expect(try await outputs.next()?.node == .string(text: "recovered"))
            #expect(execution.renderRequests.count == 2)
        }
    }

    /// A render waits for the worker without a limit, so dispose has to be
    /// what ends the wait.
    @Test(.timeLimit(.minutes(1)))
    func rustRuntimeFailsPendingRendersOnDispose() async throws {
        let workers = StubWorkerRuntime()
        let runtime = makeRustRuntime(workers: workers)
        let render = await runtime.renderMessage(
            roomId: "room", messageId: "m1", messageType: "t", messageData: Data()
        )
        _ = await workers.executionsDelivered.first { _ in true }
        await runtime.dispose()

        await #expect(throws: CancellationError.self) {
            for try await _ in render {}
        }
    }

    @Test(.timeLimit(.minutes(1)))
    func disposingChatCancelsItsRenderWhilePocketKeepsTheWorkerRunning() async throws {
        let execution = MockProductExecution()
        execution.keepsRenderStreamOpen = true
        let workers = workersRunning(execution)
        let pocket = try TrUAPIPocketHandler(productId: chatProduct, runtime: workers)
        defer { pocket.dispose() }
        let runtime = makeRustRuntime(workers: workers)
        try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
        let render = await runtime.renderMessage(
            roomId: "room", messageId: "m1", messageType: "t", messageData: Data()
        )
        await execution.awaitRenderRequest()

        await runtime.dispose()

        var cancellation = execution.renders[0].cancellation.makeAsyncIterator()
        try #require(await cancellation.next())
        await #expect(throws: CancellationError.self) {
            for try await _ in render {}
        }
        #expect(workers.references.releaseCounts == [0, 1])
    }

    @Test(.timeLimit(.minutes(1)))
    func aCompletedMessageDrawsAgainOnTheReplacementWorker() async throws {
        let first = MockProductExecution()
        first.renderNodes = [.string(text: "hello")]
        let replacement = MockProductExecution()
        replacement.renderNodes = [.string(text: "updated")]
        let workers = workersRunning(first)
        let runtime = makeRustRuntime(workers: workers)

        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
            let stream = await runtime.renderMessage(
                roomId: "room", messageId: "m1", messageType: "t", messageData: Data([1])
            )
            var outputs = stream.makeAsyncIterator()
            #expect(try await outputs.next()?.node == .string(text: "hello"))

            workers.publish([:])
            workers.publish([chatProduct: replacement])
            #expect(try await outputs.next()?.node == .string(text: "updated"))
            let request = ProductRendererRenderRequest(
                context: .chatMessage(roomId: "room", messageId: "m1", messageType: "t"),
                payload: Data([1])
            )
            #expect(first.renderRequests == [request])
            #expect(replacement.renderRequests == first.renderRequests)
        }
    }

    /// A cell can decode before the product's worker is up. The render waits for
    /// the worker: failing once would leave the cell dead for the session,
    /// because `ProductMessageDecoder` never evicts.
    @Test(.timeLimit(.minutes(1)))
    func rustRuntimeRenderWaitsForTheWorkerToComeUp() async throws {
        let workers = StubWorkerRuntime()
        let execution = MockProductExecution()
        execution.renderNodes = [.string(text: "late")]
        let runtime = makeRustRuntime(workers: workers)

        try await disposing(runtime) {
            let render = await runtime.renderMessage(
                roomId: "room", messageId: "m1", messageType: "t", messageData: Data([1])
            )
            _ = await workers.executionsDelivered.first { _ in true }
            workers.publish([chatProduct: execution])
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))

            var outputs = render.makeAsyncIterator()
            #expect(try await outputs.next()?.node == .string(text: "late"))
            let request = ProductRendererRenderRequest(
                context: .chatMessage(roomId: "room", messageId: "m1", messageType: "t"),
                payload: Data([1])
            )
            #expect(execution.renderRequests == [request])
        }
    }

    /// The rust path opts out of the native bot's typing delay: its callbacks are
    /// synchronous and hold a core dispatch thread for the whole wait.
    @Test func rustChatSurfaceSendsWithoutTheTypingDelay() {
        #expect(ProductChatSurface().messageDeliveryDelay.delayDuration == 0)
    }

    /// The core rejects an empty room id coming back, so a roomless chat must fail
    /// here rather than reach the product as an unanswerable message.
    @Test func rustRuntimeRejectsRoomlessChats() async throws {
        let execution = MockProductExecution()
        let runtime = makeRustRuntime(workers: workersRunning(execution))
        try await runtime.start(messagingSupport: .init(bot: nil, context: nil))

        await #expect(throws: TrUAPIChatHandler.ChatSeamError.roomlessChat) {
            try await runtime.onUserMessage(text: "hi", roomId: nil)
        }
        #expect(execution.publishedChatActions.isEmpty)

        // The renderer context is addressed by room, so a roomless render is
        // refused before it reaches the core rather than sent with an empty id.
        let render = await runtime.renderMessage(
            roomId: nil, messageId: "m1", messageType: "t", messageData: Data()
        )
        await #expect(throws: TrUAPIChatHandler.ChatSeamError.roomlessChat) {
            for try await _ in render {}
        }
        #expect(execution.renderRequests.isEmpty)

        await runtime.dispose()
    }

    /// A worker release restarts the worker under the open chat; the handler must reach the new
    /// worker without asking for it again, since the core still counts the request it holds.
    @Test(.timeLimit(.minutes(1)))
    func rustRuntimeFollowsARestartedWorker() async throws {
        let previous = MockProductExecution()
        let workers = workersRunning(previous)
        let runtime = makeRustRuntime(workers: workers)
        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))

            try await runtime.onUserMessage(text: "before", roomId: "room")
            _ = await previous.chatActions.stream.first { _ in true }
            let restarted = MockProductExecution()
            workers.publish([chatProduct: restarted])
            try await runtime.onUserMessage(text: "after", roomId: "room")
            _ = await restarted.chatActions.stream.first { _ in true }
            await runtime.dispatchEvent(
                roomId: "room", messageId: "m1", messageType: "t", actionId: "join", payload: "p"
            )

            #expect(previous.publishedChatActions == [HostChatActionSubscribeItem(
                roomId: "room", peer: "native", payload: .messagePosted(.text(text: "before"))
            )])
            #expect(previous.publishedRendererActions.isEmpty)
            #expect(restarted.publishedChatActions == [HostChatActionSubscribeItem(
                roomId: "room", peer: "native", payload: .messagePosted(.text(text: "after"))
            )])
            #expect(restarted.publishedRendererActions == [HostRendererActionSubscribeItem(
                context: .chatMessage(roomId: "room", messageId: "m1", messageType: "t"),
                actionId: "join", payload: Data("p".utf8)
            )])
            #expect(workers.references.acquired == [chatProduct])
            #expect(workers.references.released.isEmpty)
        }
    }

    @Test(.timeLimit(.minutes(1)))
    func chatForwardsTheCurrentRoomsAndUpdatesToEachRunningWorker() async throws {
        let bot = ChatSampleExtension(logger: StubLogger())
        let rooms = ChatExtensionDiscoverContext(
            settings: InMemorySettingsManager(),
            storageFacade: UserDataStorageTestFacade(),
            operationQueue: OperationQueue(),
            logger: StubLogger()
        )
        let first = MockProductExecution()
        let replacement = MockProductExecution()
        let workers = workersRunning(first)
        let runtime = makeRustRuntime(workers: workers)
        var firstUpdates = first.roomChanges.stream.makeAsyncIterator()
        var replacementUpdates = replacement.roomChanges.stream.makeAsyncIterator()
        var states = workers.executionsDelivered.makeAsyncIterator()
        let lobby = ChatRoom(roomId: "lobby", participatingAs: .roomHost)
        let news = ChatRoom(roomId: "news", participatingAs: .roomHost)

        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: bot, context: rooms))
            _ = await states.next()
            #expect(await firstUpdates.next() == [])

            _ = try await rooms.createRoom(for: bot, roomId: "lobby", name: nil, icon: nil)
            #expect(await firstUpdates.next() == [lobby])

            workers.publish([:])
            _ = await states.next()
            workers.publish([chatProduct: replacement])
            #expect(await replacementUpdates.next() == [lobby])

            _ = try await rooms.createRoom(for: bot, roomId: "news", name: nil, icon: nil)
            #expect(await replacementUpdates.next()?.sorted { $0.roomId < $1.roomId } == [lobby, news])
        }

        first.roomChanges.continuation.finish()
        #expect(await firstUpdates.next() == nil)
        #expect(workers.readinessObservations == (started: 1, cancelled: 1))
        #expect(workers.references.released == [chatProduct])
    }

    @Test(.timeLimit(.minutes(1)))
    func rustRuntimeRendersADockedFooterCardUnderTheFooterContext() async throws {
        let execution = MockProductExecution()
        execution.renderNodes = [.string(text: "docked")]
        let runtime = makeRustRuntime(workers: workersRunning(execution))
        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
            let stream = await runtime.renderRoomFooter(
                roomId: "room", messageType: "register", payload: Data([1])
            )
            var outputs = stream.makeAsyncIterator()
            #expect(try await outputs.next()?.node == .string(text: "docked"))
            let request = ProductRendererRenderRequest(
                context: .chatRoomFooter(roomId: "room", messageType: "register"),
                payload: Data([1])
            )
            #expect(execution.renderRequests == [request])
        }
    }

    /// The core routes a press by context, so a footer press addressed as a chat
    /// message would reach no card the product drew.
    @Test func rustRuntimePublishesAFooterTapUnderTheFooterContext() async throws {
        let execution = MockProductExecution()
        let runtime = makeRustRuntime(workers: workersRunning(execution))
        try await runtime.start(messagingSupport: .init(bot: nil, context: nil))

        await runtime.dispatchRoomFooterEvent(
            roomId: "room", messageType: "register", actionId: "join", payload: "p"
        )

        let rendererAction = try #require(execution.publishedRendererActions.first)
        #expect(execution.publishedRendererActions.count == 1)
        #expect(rendererAction.actionId == "join")
        #expect(rendererAction.payload == Data("p".utf8))
        if case let .chatRoomFooter(roomId, messageType) = rendererAction.context {
            #expect(roomId == "room")
            #expect(messageType == "register")
        } else {
            Issue.record("a footer press must be addressed by a chatRoomFooter context")
        }

        await runtime.dispose()
    }

    /// A footer stream can end before the product has drawn, and the card has
    /// to appear once the product can draw it.
    @Test(.timeLimit(.minutes(1)))
    func aDockedCardWhoseFirstStreamDrewNothingIsReopened() async throws {
        let execution = MockProductExecution()
        let runtime = makeRustRuntime(workers: workersRunning(execution))

        try await disposing(runtime) {
            try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
            let viewModel = try dockedCard(from: makeFooterDecoder(runtime: runtime))

            await execution.awaitRenderRequest()
            execution.renderNodes = [.spacer(modifiers: [])]
            await execution.awaitRenderRequest()
            try await waitUntil { await viewModel.node != nil }

            #expect(execution.renderRequests.count == 2)
            #expect(await viewModel.node != nil)
        }
    }

    /// The chat rebuilds its input configuration on every feed update, and each
    /// fresh card would open another render stream on the product.
    @Test func aFeedUpdateKeepsTheDockedCardItAlreadyRenders() async throws {
        let execution = MockProductExecution()
        execution.keepsRenderStreamOpen = true
        let runtime = makeRustRuntime(workers: workersRunning(execution))
        try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
        let decoder = makeFooterDecoder(runtime: runtime)

        let first = try dockedCard(from: decoder)
        let second = try dockedCard(from: decoder)

        #expect(first === second)

        await runtime.dispose()
    }

    /// The product replaces its card on every update and may clear it, and each
    /// card left drawing would hold a render stream open on the product.
    @Test func aReplacedOrClearedCardStopsDrawing() async throws {
        let execution = MockProductExecution()
        execution.keepsRenderStreamOpen = true
        let runtime = makeRustRuntime(workers: workersRunning(execution))
        try await runtime.start(messagingSupport: .init(bot: nil, context: nil))
        let decoder = makeFooterDecoder(runtime: runtime)

        // Given
        let first = try dockedCard(from: decoder, payload: Data([1]))
        await execution.awaitRenderRequest()

        // When
        let second = try dockedCard(from: decoder, payload: Data([2]))
        await execution.awaitRenderRequest()

        // Then
        try #require(first.renderTask?.isCancelled == true)
        await first.renderTask?.value
        #expect(second.renderTask?.isCancelled == false)

        // When
        decoder.clearRoomFooterCard(roomId: "room")

        // Then
        try #require(second.renderTask?.isCancelled == true)
        await second.renderTask?.value
        #expect(execution.renderRequests.count == 2)
        #expect(try dockedCard(from: decoder, payload: Data([2])) !== second)

        await runtime.dispose()
    }
}
