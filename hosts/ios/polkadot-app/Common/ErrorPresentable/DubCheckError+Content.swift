import Foundation
import TrUAPIHost
import UIKitExt

extension DubCheckError: @retroactive ErrorContentConvertible {
    public func toErrorContent() -> ErrorContent {
        switch self {
        case .OutOfService:
            ErrorContent(
                title: String(localized: .Stack.claimUsernameOutOfServiceTitle),
                message: String(localized: .Stack.claimUsernameOutOfServiceMessage)
            )
        case .RestartRequired:
            ErrorContent(
                title: String(localized: .Stack.claimUsernameRestartRequiredTitle),
                message: String(localized: .Stack.claimUsernameRestartRequiredMessage)
            )
        case .Unreachable:
            ErrorContent(
                title: String(localized: .Common.error),
                message: String(localized: .claimUsernameActionError)
            )
        }
    }
}
