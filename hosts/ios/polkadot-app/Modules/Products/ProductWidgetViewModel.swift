import Foundation
import PolkadotUI
import Products

@Observable
final class ProductWidgetViewModel: WidgetNodeProviding {
    @MainActor private(set) var node: CustomMessageWidgetNode?

    private(set) var renderTask: Task<Void, Never>?

    convenience init(
        roomId: String?,
        messageId: String,
        messageType: String,
        messageData: Data,
        runtime: ChatRuntimeProtocol,
        logger: LoggerProtocol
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
            logger: logger
        )
    }

    init(
        messageId: String,
        render: @escaping () async -> AsyncThrowingStream<ChatRendererOutput, Error>,
        logger: LoggerProtocol
    ) {
        renderTask = Task { [weak self] in
            do {
                for try await case let .native(node) in await render() {
                    guard let self, !Task.isCancelled else { return }
                    let resolved = node.toWidgetNode()
                    await MainActor.run { self.node = resolved }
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
}
