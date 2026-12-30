import Foundation
import UIKitExt
@testable import polkadot_app

/// Accepts every call and does nothing, for a bot that needs no worker.
final class IdleChatRuntime: ChatRuntimeProtocol, @unchecked Sendable {
    /// Yields once per `dispose()`.
    let disposals: AsyncStream<Void>
    private let disposal: AsyncStream<Void>.Continuation

    init() {
        (disposals, disposal) = AsyncStream.makeStream()
    }

    func start(messagingSupport _: ProductChatBinding) async throws {}
    func onUserMessage(text _: String, roomId _: String?) async throws {}

    func renderMessage(
        roomId _: String?,
        messageId _: String,
        messageType _: String,
        messageData _: Data
    ) async -> AsyncThrowingStream<ChatRendererOutput, Error> {
        AsyncThrowingStream { $0.finish() }
    }

    func dispatchEvent(
        roomId _: String?,
        messageId _: String,
        messageType _: String?,
        actionId _: String,
        payload _: String?
    ) async {}

    @MainActor func attach(presentationView _: ControllerBackedProtocol) {}

    func dispose() async {
        disposal.yield()
    }
}
