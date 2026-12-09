import Foundation
import TrUAPIHost
@testable import polkadot_app

/// Reports fixed stack services, or none.
final class StubStackServices: StackServicesProviding, @unchecked Sendable {
    let current: AppStackServices?

    init(_ current: AppStackServices? = .stub) {
        self.current = current
    }

    func services() -> AppStackServices? { current }

    func launchServices() -> StackServices? { nil }
}

extension AppStackServices {
    static let stub = AppStackServices(
        dubUrl: URL(string: "https://dub.example.com/")!,
        turnUrl: URL(string: "https://turn.example.com/")!,
        ipfsGatewayUrl: URL(string: "https://ipfs.example.com/ipfs/")!,
        dotNsContentResolver: Data(repeating: 0xD2, count: 20),
        dotNsRegistry: nil,
        accountDataStore: nil,
        coinageInstanceId: 0
    )
}
