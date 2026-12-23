import Foundation
import Operation_iOS
import StructuredConcurrency
import Testing
import SubstrateSdk
import TrUAPIHost
@testable import polkadot_app

@Suite("ExtrinsicToolsByVersion")
struct ExtrinsicToolsByVersionTests {
    @Test("a runtime upgrade that moves the transaction to another pipeline switches to tools built for it")
    func upgradeSwitchesTools() async throws {
        let versions = StubExtrinsicVersionProvider(version: .V5(extensionVersion: 0))
        let tools = makeTools(versionProvider: versions)

        let beforeUpgrade = try await tools.current()
        versions.version = .V5(extensionVersion: 1)
        let afterUpgrade = try await tools.current()

        #expect([beforeUpgrade, afterUpgrade] == [.V5(extensionVersion: 0), .V5(extensionVersion: 1)])
    }

    @Test("tools are built once per version, and the kind of transaction decides the version")
    func toolsBuiltOncePerVersion() async throws {
        let versions = StubExtrinsicVersionProvider(version: .V4)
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

    @Test("a wrapper made before a runtime upgrade submits with the tools for the upgraded runtime")
    func wrapperResolvesVersionWhenRun() async throws {
        let versions = StubExtrinsicVersionProvider(version: .V5(extensionVersion: 0))
        let wrapper = makeTools(versionProvider: versions).resolvingWrapper { version in
            .createWithResult(version)
        }

        versions.version = .V5(extensionVersion: 1)

        #expect(try await wrapper.asyncExecute() == .V5(extensionVersion: 1))
    }

    private func makeTools(versionProvider: ExtrinsicVersionProviding) -> ExtrinsicToolsByVersion<Extrinsic.Version> {
        ExtrinsicToolsByVersion(
            chainId: AppConfig.Chains.peopleChain,
            transaction: .installationRegistration,
            versionProvider: versionProvider
        ) { $0 }
    }
}
