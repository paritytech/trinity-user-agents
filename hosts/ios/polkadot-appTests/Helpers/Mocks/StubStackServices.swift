import Foundation
import TrUAPIHost
@testable import polkadot_app

/// Reports fixed stack services, or none, and whether the app runs those of the core, recording what it was asked.
final class StubStackServices: StackServicesProviding, @unchecked Sendable {
    let current: AppStackServices?
    let runsTheCoresServices: Bool
    private let lock = NSLock()
    private var askedAbout: [StackServices] = []

    init(_ current: AppStackServices? = .stub, runsTheCoresServices: Bool = true) {
        self.current = current
        self.runsTheCoresServices = runsTheCoresServices
    }

    var asked: [StackServices] { lock.withLock { askedAbout } }

    func services() -> AppStackServices? { current }

    func runs(_ services: StackServices) -> Bool {
        lock.withLock { askedAbout.append(services) }
        return runsTheCoresServices
    }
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
