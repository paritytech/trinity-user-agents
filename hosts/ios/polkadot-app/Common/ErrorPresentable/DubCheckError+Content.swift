import Foundation
import TrUAPIHost
import UIKitExt

extension DubCheckError: @retroactive ErrorContentConvertible {
    public func toErrorContent() -> ErrorContent {
        switch self {
        case .OutOfService:
            ErrorContent(
                title: String(localized: .claimUsernameOutOfServiceTitle),
                message: String(localized: .claimUsernameOutOfServiceMessage)
            )
        case .RestartRequired:
            ErrorContent(
                title: String(localized: .claimUsernameRestartRequiredTitle),
                message: String(localized: .claimUsernameRestartRequiredMessage)
            )
        case .Unreachable:
            ErrorContent(
                title: String(localized: .Common.error),
                message: String(localized: .claimUsernameActionError)
            )
        }
    }
}
