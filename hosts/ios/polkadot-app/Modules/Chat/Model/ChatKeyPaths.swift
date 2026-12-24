import Foundation
import KeyDerivation
import SubstrateSdk
import TrUAPIHost

enum ChatKeyPathsError: Error, Equatable {
    case invalidJunction(String)
}

enum ChatKeyPaths {
    static func statement(stack: Stack, peerAccountId: AccountId) throws -> String {
        try perChatPath(stack: stack, role: "peer-statement", peerAccountId: peerAccountId)
    }

    /// Shared by all chats: promotion only needs an unexpired authorization, so per-chat accounts just add claims.
    static func hop(stack: Stack) throws -> String {
        try ProductDerivationPath.productRoot(productId: BuiltInProduct.chat(on: stack)) + "//hop"
    }

    static func request(requestId: String, period: UInt32) throws -> String {
        try oneShotPath(namespace: "chat-request", requestId: requestId, period: period)
    }

    static func accept(requestId: String, period: UInt32) throws -> String {
        try oneShotPath(namespace: "chat-accept", requestId: requestId, period: period)
    }

    /// A request id becomes a path junction, so it can't be empty or contain the separator.
    static func validateRequestId(_ requestId: String) throws {
        guard !requestId.isEmpty, !requestId.contains("/") else {
            throw ChatKeyPathsError.invalidJunction(requestId)
        }
    }
}

private extension ChatKeyPaths {
    // The 0x prefix makes the junction parser take the peer id as raw chain code, not as a number or string.
    static func perChatPath(stack: Stack, role: String, peerAccountId: AccountId) throws -> String {
        try ProductDerivationPath.productRoot(productId: BuiltInProduct.chat(on: stack)) +
            "//\(role)//" + peerAccountId.toHex(includePrefix: true)
    }

    static func oneShotPath(namespace: String, requestId: String, period: UInt32) throws -> String {
        try validateRequestId(requestId)

        return "//\(namespace)//\(requestId)//\(period)"
    }
}
