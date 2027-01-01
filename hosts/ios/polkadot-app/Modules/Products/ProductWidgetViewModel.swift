import Foundation
import Materials
import PolkadotUI
import Products
import TrUAPIHost

@Observable
final class ProductWidgetViewModel: WidgetNodeProviding {
    @MainActor private(set) var node: CustomMessageWidgetNode?

    private(set) var renderTask: Task<Void, Never>?
    /// Made with the first tree that holds Materials, so a message that never draws them holds no face.
    @MainActor private(set) var materialsFace: MaterialsFace?
    private let makeMaterialsFace: (@MainActor () -> MaterialsFace)?

    convenience init(
        roomId: String?,
        messageId: String,
        messageType: String,
        messageData: Data,
        runtime: ChatRuntimeProtocol,
        logger: LoggerProtocol,
        makeMaterialsFace: (@MainActor () -> MaterialsFace)? = nil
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
            makeMaterialsFace: makeMaterialsFace
        )
    }

    init(
        messageId: String,
        render: @escaping () async -> AsyncThrowingStream<ChatRendererOutput, Error>,
        logger: LoggerProtocol,
        makeMaterialsFace: (@MainActor () -> MaterialsFace)? = nil
    ) {
        self.makeMaterialsFace = makeMaterialsFace
        renderTask = Task { [weak self] in
            do {
                for try await case let .native(tree) in await render() {
                    guard let self, !Task.isCancelled else { return }
                    let resolved = tree.toWidgetNode()
                    await MainActor.run {
                        self.showMaterials(of: tree)
                        self.node = resolved
                    }
                    #if targetEnvironment(simulator)
                        TrUAPIE2EMarkers.write("custom-renderer-update", logger: logger)
                    #endif
                }
            } catch is CancellationError {
                return
            } catch {
                logger.error("Widget render stream failed for \(messageId): \(error)")
            }
        }
    }

    deinit {
        renderTask?.cancel()
    }

    /// Draws this message's Materials nodes, or nil where the message draws them Plain.
    var materialsDrawer: WidgetMaterialsDrawer? {
        guard makeMaterialsFace != nil else { return nil }
        return WidgetMaterialsDrawer { [weak self] index, children, state in
            self?.materialsFace?.drawer(index, children, state: state) ?? children
        }
    }
}

private extension ProductWidgetViewModel {
    /// A tree with no Materials needs no face until the message drew one. Once it has, every tree
    /// goes to the face, so the resolution of the old one ends.
    @MainActor
    func showMaterials(of tree: RendererNode) {
        if materialsFace == nil {
            guard tree.holdsMaterials else { return }
            materialsFace = makeMaterialsFace?()
        }
        materialsFace?.show(tree)
    }
}
