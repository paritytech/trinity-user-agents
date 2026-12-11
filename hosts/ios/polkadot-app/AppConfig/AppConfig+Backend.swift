import Foundation

extension AppConfig {
    /// The stack's DUB.
    enum Backend {
        static var baseUrl: URL {
            StackServicesStore.shared.services()!.dubUrl
        }

        /// The issuer of TURN credentials, which takes the DUB's tokens.
        static var turnUrl: URL {
            StackServicesStore.shared.services()!.turnUrl
        }
    }
}
