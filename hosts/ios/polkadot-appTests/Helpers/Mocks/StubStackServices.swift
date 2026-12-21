import Foundation
import TrUAPIHost
@testable import polkadot_app

/// Reports fixed stack services, or none.
final class StubStackServices: StackServicesStoreProtocol, @unchecked Sendable {
    private let current: StackServices?

    init(_ current: StackServices? = .stub) {
        self.current = current
    }

    func services() -> StackServices? { current }
}

extension StackServices {
    static let stub = StackServices(
        chains: [],
        hopNodes: [],
        dub: "https://dub.example.com/",
        turn: "https://turn.example.com/",
        ipfsGateway: "https://ipfs.example.com/ipfs/",
        dotnsContentResolver: Data(repeating: 0xD2, count: 20),
        dotnsRegistry: nil,
        accountDataStore: nil,
        coinageInstance: 0,
        paymentAsset: nil
    )
}
