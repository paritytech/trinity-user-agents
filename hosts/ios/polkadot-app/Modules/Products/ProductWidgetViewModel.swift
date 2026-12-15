import Foundation
import Materials
import PolkadotUI
import Products
import TrUAPIHost

@Observable
final class ProductWidgetViewModel: WidgetNodeProviding {
    @MainActor private(set) var node: CustomMessageWidgetNode?
    /// Offsets the product set on its keyed gestures since its last tree.
    let gestureOffsets: GestureOffsets? = GestureOffsets()

    private let messageId: String
    private let render: () async -> AsyncThrowingStream<ChatRendererOutput, Error>
    private let logger: LoggerProtocol
    /// Not private: tests await this instead of a wall clock. Under a loaded
    /// runner a fixed sleep expires before the loop reopens the stream, which
    /// reads as "never retried" even though the retry is on its way.
    private(set) var renderTask: Task<Void, Never>?
    private let retryDelay: Duration
    /// Made with the first tree, so a message that never draws holds no face.
    @MainActor private(set) var materialsFace: MaterialsFace?
    private let makeMaterialsFace: (@MainActor () -> MaterialsFace)?

    /// Streams in a row that end or fail without drawing, after which the body
    /// is given up. The runtime retries the throws that precede a stream; this
    /// covers a stream that fails, or that ends before drawing. Without it the
    /// cell keeps whatever it last showed — a spinner, or a body the product
    /// can no longer update — for as long as the decoder caches this view
    /// model, which is the bot's lifetime. A stream that drew starts the count
    /// again: every resume that closes the product connection fails each open
    /// render, and each has to be opened again however many the cell has seen.
    private static let renderAttempts = 3

    convenience init(
        roomId: String?,
        messageId: String,
        messageType: String,
        messageData: Data,
        runtime: ChatRuntimeProtocol,
        logger: LoggerProtocol,
        makeMaterialsFace: (@MainActor () -> MaterialsFace)? = nil,
        retryDelay: Duration = .seconds(1)
    ) {
        self.init(
            messageId: messageId,
            render: {
                await runtime.renderMessage(
                    roomId: roomId,
                    messageId: messageId,
                    messageType: messageType,
                    messageData: messageData
                )
            },
            logger: logger,
            makeMaterialsFace: makeMaterialsFace,
            retryDelay: retryDelay
        )
    }

    /// Draws whatever `render` streams, under `messageId` in the logs.
    init(
        messageId: String,
        render: @escaping () async -> AsyncThrowingStream<ChatRendererOutput, Error>,
        logger: LoggerProtocol,
        makeMaterialsFace: (@MainActor () -> MaterialsFace)? = nil,
        retryDelay: Duration = .seconds(1)
    ) {
        self.messageId = messageId
        self.makeMaterialsFace = makeMaterialsFace
        self.render = render
        self.logger = logger
        self.retryDelay = retryDelay

        renderTask = Task { [weak self] in
            guard let self else { return }

            var emptyStreamsInARow = 0
            while true {
                // Republishing `node` from this same instance is what reaches the
                // cell: it is observed, so nothing has to reconfigure it.
                let outcome = await draw()
                switch outcome {
                case .cancelled,
                     .ended(drew: true):
                    return
                case let .failed(error, _) where error is CancellationError:
                    // The runtime is disposed: every reopen would fail the same way.
                    return
                case let .failed(_, drew):
                    emptyStreamsInARow = drew ? 0 : emptyStreamsInARow + 1
                case .ended(drew: false):
                    emptyStreamsInARow += 1
                }

                guard emptyStreamsInARow < Self.renderAttempts else { break }
                try? await Task.sleep(for: retryDelay)
            }

            logger.error("Widget render gave up after \(Self.renderAttempts) streams drew nothing: \(messageId)")
        }
    }

    deinit {
        renderTask?.cancel()
    }

    /// Draws this message's Materials nodes, or nil where the message draws them Plain.
    var materialsDrawer: WidgetMaterialsDrawer? {
        guard makeMaterialsFace != nil else { return nil }
        return WidgetMaterialsDrawer { [weak self] index, bleed, children, state in
            self?.materialsFace?.drawer(index, bleed: bleed, children, state: state) ?? children
        }
    }

    /// The state of this message's Touch nodes, or nil where they draw their children alone.
    var touchAreas: WidgetTouchAreas? {
        guard makeMaterialsFace != nil else { return nil }
        return WidgetTouchAreas { [weak self] index, size in
            self?.materialsFace?.touchAreas(index, size: size)
        }
    }
}

private extension ProductWidgetViewModel {
    /// A tree with no Materials and no Touch node needs no face until the message drew one. Once it has, every tree
    /// goes to the face, so the resolution of the old one ends.
    @MainActor
    func showMaterials(of tree: RendererNode) {
        if materialsFace == nil {
            guard tree.holdsMaterialsOrTouch else { return }
            materialsFace = makeMaterialsFace?()
        }
        materialsFace?.show(tree)
    }

    enum RenderOutcome {
        /// The stream closed on its own. `drew` says whether it produced a tree
        /// first — a tree the host cannot map counts, since reopening maps it the
        /// same way. A body that never arrived is worth another stream.
        case ended(drew: Bool)
        /// The stream threw. Whatever it drew stays on screen while the reopen
        /// runs, so a mid-stream drop does not blank the cell. `drew` says
        /// whether it produced a tree before throwing.
        case failed(Error, drew: Bool)
        /// This view model was released; nothing more to do.
        case cancelled
    }

    /// One render, from a fresh stream.
    func draw() async -> RenderOutcome {
        let stream = await render()

        var drew = false
        do {
            for try await output in stream {
                guard !Task.isCancelled else { return .cancelled }

                // An offset update moves one keyed gesture: no tree to map, and nothing else draws again.
                if case let .native(.setOffset(key, offsetX, offsetY)) = output {
                    // Offsets travel in hundredths of a logical pixel. Handed over here first, so a frame waiting for
                    // this answer can draw it before the hop below reaches the main thread.
                    gestureOffsets?.deliver(
                        key: key,
                        offset: CGPoint(x: Double(offsetX) / 100, y: Double(offsetY) / 100)
                    )
                    await MainActor.run {
                        self.gestureOffsets?.applyDelivered()
                    }
                    continue
                }

                // Shapes added to one keyed mask: no tree to map, and only that mask draws again.
                if case let .native(.extendMask(key, shapes)) = output {
                    // Handed over here first, like an offset, so the frame that sent the move can draw these shapes.
                    gestureOffsets?.deliver(key: key, shapes: shapes.map(\.widgetShape))
                    await MainActor.run {
                        self.gestureOffsets?.applyDelivered()
                    }
                    continue
                }

                let resolved: CustomMessageWidgetNode? =
                    switch output {
                    case let .native(node):
                        node.toWidgetNode()
                    }
                await MainActor.run {
                    // A tree always wins over the offsets set before it.
                    self.gestureOffsets?.treeArrived(masks: resolved?.keyedMasks ?? [:])
                    if case let .native(tree) = output { self.showMaterials(of: tree) }
                    self.node = resolved
                }
                drew = true
                #if targetEnvironment(simulator)
                    TrUAPIE2EMarkers.write("custom-renderer-update", logger: logger)
                #endif
            }
        } catch {
            guard !Task.isCancelled else { return .cancelled }
            logger.error("Widget render stream failed for \(messageId): \(error)")
            return .failed(error, drew: drew)
        }
        // Cancelling ends the stream without an error, which would otherwise read as a stream that drew nothing.
        guard !Task.isCancelled else { return .cancelled }
        return .ended(drew: drew)
    }
}

private extension RendererNode {
    var holdsMaterialsOrTouch: Bool {
        switch self {
        case .materials, .touch:
            true
        case let .box(_, _, children),
             let .column(_, _, children),
             let .row(_, _, children),
             let .text(_, _, children),
             let .button(_, _, children),
             let .gesture(_, _, children):
            children.contains { $0.holdsMaterialsOrTouch }
        case .nil,
             .string,
             .image,
             .spacer,
             .textField,
             .setOffset,
             .extendMask:
            false
        }
    }
}
