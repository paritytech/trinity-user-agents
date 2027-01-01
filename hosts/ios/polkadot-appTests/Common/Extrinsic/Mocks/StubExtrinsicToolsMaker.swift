import SubstrateSdk
@testable import polkadot_app

/// Its tools are the version they were made for.
final class StubExtrinsicToolsMaker: ExtrinsicToolsMaking {
    private(set) var made: [Extrinsic.Version] = []

    func makeTools(for version: Extrinsic.Version) throws -> Extrinsic.Version {
        made.append(version)
        return version
    }
}
