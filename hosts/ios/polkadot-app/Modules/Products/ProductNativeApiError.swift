import Foundation

enum ProductNativeApiError: Error, LocalizedError {
    case chatBotMissing
    case messagesNotSupported
    case navigationForbidden
    case scheduleLimitReached

    var errorDescription: String? {
        switch self {
        case .chatBotMissing:
            "Product bot was deallocated"
        case .messagesNotSupported:
            "Messages are not supported"
        case .navigationForbidden:
            "Navigation is not allowed in this context"
        case .scheduleLimitReached:
            "Schedule limit reached (maximum 64)"
        }
    }
}
