import Foundation

protocol FirebaseInstallationInfoProviding: AnyObject {
    var environment: String { get }

    func firebaseInstallationId() async throws -> String
}
