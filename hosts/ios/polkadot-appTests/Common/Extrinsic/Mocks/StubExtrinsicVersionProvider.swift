import SubstrateSdk
import TrUAPIHost

@testable import polkadot_app

final class StubExtrinsicVersionProvider: ExtrinsicVersionProviding, @unchecked Sendable {
    var version: Extrinsic.Version
    private(set) var asked: [HostTransaction] = []

    init(version: Extrinsic.Version) {
        self.version = version
    }

    func getExtrinsicVersion(
        for _: ChainId,
        building transaction: HostTransaction
    ) async throws -> Extrinsic.Version {
        asked.append(transaction)
        return version
    }
}
