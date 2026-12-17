import Foundation

protocol RemoteConfigFlagsManaging: AnyObject {
    var environment: String { get }

    func flags() -> [RemoteConfigFlag]
    func save(value: Bool, for flag: RemoteConfigFlag)
    func installationId() async throws -> String
}
