import Foundation

/// What the app still lacks before its features start. Their config and service accessors trap without these.
enum MissingLaunchInput: Equatable {
    case remoteConfig
    case stackServices

    /// The first input missing, or `nil` when the applied Remote Config is valid and the stack's services were read.
    static func first(appliedConfig: RemoteAppConfig?, stackServices: StackServicesProviding) -> MissingLaunchInput? {
        guard appliedConfig?.isValid == true else {
            return .remoteConfig
        }
        guard stackServices.services() != nil else {
            return .stackServices
        }
        return nil
    }
}
