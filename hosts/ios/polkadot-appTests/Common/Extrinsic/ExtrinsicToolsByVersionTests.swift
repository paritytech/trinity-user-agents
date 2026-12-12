import Foundation
import Testing
import SubstrateSdk
import TrUAPIHost
@testable import polkadot_app

@Suite("ExtrinsicToolsByVersion")
struct ExtrinsicToolsByVersionTests {
    @Test("a runtime upgrade that moves the transaction to another pipeline switches to tools built for it")
    func upgradeSwitchesTools() async throws {
        let versions = StubVersionProvider(version: .V5(extensionVersion: 0))
        let tools = makeTools(versionProvider: versions)

        let beforeUpgrade = try await tools.current()
        versions.version = .V5(extensionVersion: 1)
        let afterUpgrade = try await tools.current()

        #expect([beforeUpgrade, afterUpgrade] == [.V5(extensionVersion: 0), .V5(extensionVersion: 1)])
    }

    @Test("tools are built once per version, and the kind of transaction decides the version")
    func toolsBuiltOncePerVersion() async throws {
        let versions = StubVersionProvider(version: .V4)
        var built: [Extrinsic.Version] = []
        let tools = ExtrinsicToolsByVersion(
            chainId: AppConfig.Chains.peopleChain,
            transaction: .resources,
            versionProvider: versions
        ) { version in
            built.append(version)
            return version
        }

        _ = try await tools.current()
        _ = try await tools.current()

        #expect(built == [.V4])
        #expect(versions.asked == [.resources, .resources])
    }

    private func makeTools(versionProvider: ExtrinsicVersionProviding) -> ExtrinsicToolsByVersion<Extrinsic.Version> {
        ExtrinsicToolsByVersion(
            chainId: AppConfig.Chains.peopleChain,
            transaction: .installationRegistration,
            versionProvider: versionProvider
        ) { $0 }
    }
}

private final class StubVersionProvider: ExtrinsicVersionProviding, @unchecked Sendable {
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
