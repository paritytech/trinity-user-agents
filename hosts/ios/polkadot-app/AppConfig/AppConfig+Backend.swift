import Foundation

extension AppConfig {
    /// The stack's DUB.
    enum Backend {
        static var baseUrl: URL {
            TrUAPIBundledStack.services.urls.dub
        }

        /// The issuer of TURN credentials, which takes the DUB's tokens.
        static var turnUrl: URL {
            TrUAPIBundledStack.services.urls.turn
        }
    }
}
