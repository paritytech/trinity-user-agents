import Foundation
import os
import AsyncExtensions
import TrUAPIHost

/// The chat calls a product's bot can make. Product-room writes belong to the
/// Rust chat store; this binding serves the core's room list for bot-room checks.
protocol ProductChatMessaging: Sendable {
    func subscribeRooms() async throws -> AnyAsyncSequence<[Chat.RoomMetadata]>
}

/// Serves those calls from a chat binding.
protocol BoundProductChatMessaging: ProductChatMessaging {
    var currentMessaging: ProductChatBinding? { get }
}

extension BoundProductChatMessaging {
    func subscribeRooms() async throws -> AnyAsyncSequence<[Chat.RoomMetadata]> {
        let (context, bot) = try requireMessaging()
        return await context.subscribeRooms(for: bot)
    }
}

private extension BoundProductChatMessaging {
    /// One read of the binding, so a rebind cannot tear the `context`/`bot` pair
    /// across two separate reads.
    func requireMessaging() throws -> (ChatExtensionDiscoverContextProtocol, any ChatExtensionBotProtocol) {
        let messaging = currentMessaging
        guard let context = messaging?.context else { throw ProductNativeApiError.messagesNotSupported }
        guard let bot = messaging?.bot else { throw ProductNativeApiError.chatBotMissing }
        return (context, bot)
    }
}

/// Holds the chat binding a product's runtime serves the core from. Bound while
/// the chat surface is alive and cleared on dispose.
/// The surface is one product's, and a product outlives any one runtime bound
/// to it: every emission of the product list builds fresh runtimes, and the one
/// that is kept is not always the one that was just built. A binding therefore
/// names its owner, and only that owner can clear it, so a runtime dropped
/// without ever starting cannot take the live one's chat down with it.
final class ProductChatSurface: BoundProductChatMessaging, @unchecked Sendable {
    private struct Binding {
        let support: ProductChatBinding
        let owner: ObjectIdentifier
    }

    private struct State {
        weak var execution: TrUAPIProductExecution?
        var binding: Binding?

        func updateAccess() {
            execution?.setChatEnabled(binding?.support.context != nil && binding?.support.bot != nil)
        }
    }

    private let bound = OSAllocatedUnfairLock<State>(initialState: State())

    var currentMessaging: ProductChatBinding? {
        bound.withLock { $0.binding?.support }
    }

    func attach(_ execution: TrUAPIProductExecution) {
        bound.withLock { state in
            state.execution = execution
            state.updateAccess()
        }
    }

    func bind(_ support: ProductChatBinding, owner: AnyObject) {
        bound.withLock { state in
            state.binding = Binding(support: support, owner: ObjectIdentifier(owner))
            state.updateAccess()
        }
    }

    /// Clears the binding only while `owner` still holds it.
    func unbind(owner: AnyObject) {
        let owner = ObjectIdentifier(owner)

        bound.withLock { state in
            guard state.binding?.owner == owner else { return }
            state.binding = nil
            state.updateAccess()
        }
    }
}
