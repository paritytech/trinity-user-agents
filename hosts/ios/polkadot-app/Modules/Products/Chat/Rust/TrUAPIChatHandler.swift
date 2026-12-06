import Foundation
import Products
import StructuredConcurrency
import TrUAPIHost
import UIKitExt

/// The chat half of a product's worker.
///
/// A Chat session claims its product's worker until the session closes.
///
/// Chat traffic goes through that worker's execution: user messages publish
/// chat actions, presses publish renderer actions, widget rendering streams
/// typed renderer nodes, and the product's chat surface serves the core's
/// chat callbacks.
///
/// An actor so `start`, `dispose` and the calls between them never race on
/// runtime state.
actor TrUAPIChatHandler: ChatRuntimeProtocol {
    enum ChatSeamError: Error, Equatable {
        case notStarted
        /// The core normalizes room ids on the way back and rejects an empty one, so a
        /// chat with no room would reach the product as a message it cannot answer.
        case roomlessChat
        /// The stored message carries no product-defined type, so no
        /// `RenderContext` can name the body the action came from.
        case untypedBody
    }

    private let productId: ProductId
    private let runtime: ProductWorkerRuntimeProvider
    /// The product's own chat surface and routers, which outlive any one worker.
    private let context: ProductWorkerContext
    private let logger: LoggerProtocol

    /// What this session holds of the product's worker request, so dispose
    /// gives back exactly what start asked for and never more.
    private var workerClaim: (any WorkerClaim)?
    private var roomsForwardingTask: Task<Void, Never>?
    private let pendingMessages = AsyncStream<HostChatActionSubscribeItem>.makeStream()
    private var messageDeliveryTask: Task<Void, Never>?
    /// Renders still waiting for the worker or drawing, ended by dispose.
    private var renders: [UUID: Task<Void, Never>] = [:]
    private var started = false
    private var disposed = false

    init(
        productId: ProductId,
        runtime: @escaping ProductWorkerRuntimeProvider,
        context: ProductWorkerContext,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.productId = productId
        self.runtime = runtime
        self.context = context
        self.logger = logger
    }

    deinit {
        // Locals first: assert's and &&'s autoclosures are nonisolated;
        // direct reads of the (Sendable) stored properties are only legal
        // in the deinit body itself.
        let started = started
        let disposed = disposed
        assert(!started || disposed, "TrUAPIChatHandler dropped without dispose()")
    }

    func start(messagingSupport: ProductsNativeApi.MessagingSupport) async throws {
        guard !started, !disposed else { throw CancellationError() }
        started = true

        do {
            try startRuntime(messagingSupport: messagingSupport)
        } catch {
            // Nothing upstream tears this down, `ProductBot` only logs, so a
            // session that failed to start would keep the chat surface bound.
            await dispose()
            throw error
        }
    }

    /// Returns once the message is queued, not once it is delivered. Chat keeps
    /// a batch of messages off the screen until its extensions have taken every
    /// one, and the worker can be a long way from running. Chat records the
    /// message as processed once this returns, so one still queued when the
    /// app is killed is not offered again.
    func onUserMessage(text: String, roomId: String?) async throws {
        try checkNotDisposed()
        guard let roomId else { throw ChatSeamError.roomlessChat }
        guard workerClaim != nil else { throw ChatSeamError.notStarted }
        // A cancelled caller is a chat screen that went away before it recorded
        // this message as processed, so it offers the message again when it opens.
        try Task.checkCancellation()

        pendingMessages.continuation.yield(HostChatActionSubscribeItem(
            roomId: roomId,
            peer: "native",
            payload: .messagePosted(.text(text: text))
        ))
    }

    func renderMessage(
        roomId: String?,
        messageId: String,
        messageType: String,
        messageData: Data
    ) async -> AsyncThrowingStream<ChatRendererOutput, Error> {
        guard let roomId else {
            return AsyncThrowingStream { $0.finish(throwing: ChatSeamError.roomlessChat) }
        }
        return render(
            .chatMessage(roomId: roomId, messageId: messageId, messageType: messageType),
            payload: messageData
        )
    }

    /// Draws the card the product docked in the footer of `roomId`.
    func renderRoomFooter(
        roomId: String,
        messageType: String,
        payload: Data
    ) async -> AsyncThrowingStream<ChatRendererOutput, Error> {
        render(.chatRoomFooter(roomId: roomId, messageType: messageType), payload: payload)
    }

    /// A press inside a body the product drew is a renderer action addressed by
    /// `RenderContext`, not a chat action: `ChatActionPayload.actionTriggered`
    /// means a host-drawn `Actions` button, which this host does not raise.
    func dispatchEvent(
        roomId: String?,
        messageId: String,
        messageType: String?,
        actionId: String,
        payload: String?
    ) async {
        do {
            try checkNotDisposed()
            guard let roomId else { throw ChatSeamError.roomlessChat }
            // The core routes by context, so an action whose body we cannot name
            // would be delivered nowhere. Only this runtime needs the type: the
            // native one addresses by message id.
            guard let messageType else { throw ChatSeamError.untypedBody }
            try await publishRendererAction(
                .chatMessage(roomId: roomId, messageId: messageId, messageType: messageType),
                actionId: actionId,
                payload: payload
            )
            logger.debug("Rust chat runtime dispatched event \(actionId) for message \(messageId) to \(productId)")
        } catch is CancellationError {
            logger.debug("Rust chat runtime disposed before event \(actionId)")
        } catch {
            logger.error("Rust chat runtime failed to dispatch event \(actionId): \(error)")
        }
    }

    /// A press inside the card the product docked in the footer of `roomId`.
    func dispatchRoomFooterEvent(
        roomId: String,
        messageType: String,
        actionId: String,
        payload: String?
    ) async {
        do {
            try checkNotDisposed()
            try await publishRendererAction(
                .chatRoomFooter(roomId: roomId, messageType: messageType),
                actionId: actionId,
                payload: payload
            )
            logger.debug("Rust chat runtime dispatched footer event \(actionId) in room \(roomId) to \(productId)")
        } catch is CancellationError {
            logger.debug("Rust chat runtime disposed before footer event \(actionId)")
        } catch {
            logger.error("Rust chat runtime failed to dispatch footer event \(actionId): \(error)")
        }
    }

    @MainActor
    func attach(presentationView view: ControllerBackedProtocol) {
        context.routers.setPresentationView(view)
    }

    func dispose() async {
        guard !disposed else { return }
        // Flipped before the first suspension, so a call that arrives while the
        // tasks below end is refused.
        disposed = true

        roomsForwardingTask?.cancel()
        messageDeliveryTask?.cancel()
        for render in renders.values {
            render.cancel()
        }
        renders = [:]

        // The core keeps the bridge, and the bridge keeps the surface: unbinding
        // is what releases the chat context. Only this runtime's own binding,
        // because the surface is the product's and another runtime may hold it.
        context.chat.unbind(owner: self)

        // A release, not a close. The product's cards may still be asking for
        // the same worker, and the core stops it once the last request goes.
        workerClaim?.release()
        workerClaim = nil

        await roomsForwardingTask?.value
        roomsForwardingTask = nil
        await messageDeliveryTask?.value
        messageDeliveryTask = nil

        logger.debug("Rust chat runtime disposed for: \(productId)")
    }
}

private extension TrUAPIChatHandler {
    /// Asks for the worker and returns at once. The core starts it, retries it
    /// and gives up on a start that hangs, so there is nothing to wait for here.
    func startRuntime(
        messagingSupport: ProductsNativeApi.MessagingSupport
    ) throws {
        // Bound before the worker is asked for, so the core can never reach a
        // surface with no binding.
        context.chat.bind(messagingSupport, owner: self)

        let host = try runtime()
        guard let claim = host.claimWorker(productId: productId) else { throw ProductRuntimeError.Unsupported }
        workerClaim = claim
        startRoomsForwarding(host)
        startMessageDelivery(claim)

        logger.debug("Rust chat runtime started for: \(productId)")
    }

    func checkNotDisposed() throws {
        guard !disposed else { throw CancellationError() }
    }

    /// A persisted message can decode before the product's worker runs, and
    /// `ProductMessageDecoder` never evicts, so the render waits for the worker
    /// instead of failing the cell. Dispose ends the wait.
    func render(
        _ context: RenderContext,
        payload: Data
    ) -> AsyncThrowingStream<ChatRendererOutput, Error> {
        let request = ProductRendererRenderRequest(context: context, payload: payload)
        let id = UUID()
        return AsyncThrowingStream { continuation in
            let task = Task { [weak self] in
                do {
                    guard let execution = try await self?.waitForRenderExecution() else { throw CancellationError() }
                    for try await node in try execution.render(request) {
                        continuation.yield(.native(node))
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
                await self?.renderEnded(id)
            }
            renders[id] = task
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func renderEnded(_ id: UUID) {
        renders[id] = nil
    }

    func waitForRenderExecution() async throws -> WorkerExecution? {
        try checkNotDisposed()
        if let workerClaim { return await workerClaim.waitForExecution() }
        // A cell can request a render before the Chat session takes its claim.
        let states = try runtime().workerExecutionState(productId: productId)
        return await states.first { $0.execution != nil }?.execution
    }

    func publishRendererAction(_ context: RenderContext, actionId: String, payload: String?) async throws {
        try await requireExecution().publishRendererAction(action: HostRendererActionSubscribeItem(
            context: context,
            actionId: actionId,
            payload: payload.map { Data($0.utf8) } ?? Data()
        ))
    }

    func requireExecution() async throws -> WorkerExecution {
        guard let execution = await (try? runtime())?.runningExecution(productId) else {
            throw ChatSeamError.notStarted
        }
        return execution
    }

    func startRoomsForwarding(_ host: any ProductWorkerRuntime) {
        roomsForwardingTask = Task { [productId, logger, chat = context.chat] in
            await host.withRunningWorker(productId) { execution in
                do {
                    for try await rooms in try await chat.subscribeRooms() {
                        try Task.checkCancellation()
                        try execution.notifyChatRoomsChanged(rooms: rooms.map { $0.toChatRoom() })
                    }
                } catch {
                    guard !Task.isCancelled else { return }
                    logger.error("Rust chat runtime rooms forwarding ended: \(error)")
                }
            }
        }
    }

    /// One loop for the session, so messages reach the worker in the order they
    /// were sent.
    func startMessageDelivery(_ claim: any WorkerClaim) {
        messageDeliveryTask = Task { [productId, logger, pendingMessages] in
            defer { pendingMessages.continuation.finish() }
            for await message in pendingMessages.stream {
                guard let execution = await claim.waitForExecution(), !Task.isCancelled else { return }
                do {
                    try execution.publishChatAction(action: message)
                } catch {
                    logger.error("Rust chat runtime failed to deliver a user message to \(productId): \(error)")
                }
            }
        }
    }
}
