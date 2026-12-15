import Foundation

/// The chat surface a product's bot writes to while its chat is open.
struct ProductChatBinding {
    weak var bot: (any ChatExtensionBotProtocol)?
    let context: ChatExtensionDiscoverContextProtocol?
}
