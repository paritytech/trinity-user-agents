import Foundation

public enum ProductBotMessage {
    case text(String)
    /// `alt` is the product's one-line description, shown where the card is listed rather than drawn.
    case custom(messageType: String, data: Data, alt: String?)
}
