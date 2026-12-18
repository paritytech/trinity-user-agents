import Foundation

/// What the app still lacks before its features start. Their accessors trap without it.
enum MissingLaunchInput: Equatable {
    case remoteConfig
    case stackServices

    /// The first missing input, or `nil` when nothing is missing.
    static func first(
        appliedConfig: RemoteAppConfig?,
        stackServices: StackServicesStoreProtocol
    ) -> MissingLaunchInput? {
        guard appliedConfig?.isValid == true else {
            return .remoteConfig
        }
        guard stackServices.services() != nil else {
            return .stackServices
        }
        return nil
    }
}
