import Foundation
import ChainRegistry
import Operation_iOS
import Testing
import SubstrateMetadataHash
import SubstrateSdk
import TrUAPIHost
@testable import polkadot_app

@Suite("ExtrinsicVersionProvider")
struct ExtrinsicVersionProviderTests {
    private let chainId = AppConfig.Chains.peopleChain

    @Test("the stored metadata is not read while the chain's runtime is unavailable")
    func waitsForRuntimeSync() async {
        let items = StubMetadataItemProvider(item: StubMetadataItem(version: 1, metadata: Data([0x01])))
        let provider = ExtrinsicVersionProvider(
            chainRegistry: registry(runtime: nil),
            metadataItemProvider: items,
            versionForMetadata: StubCore(answers: [Data([0x01]): .v5(extensionVersion: 1)]).answer
        )

        await #expect(throws: BaseOperationError.self) {
            try await provider.getExtrinsicVersion(for: chainId, carrying: .resources)
        }
        #expect(items.fetches == 0)
    }

    @Test("a chain whose metadata is not stored fails instead of guessing a version")
    func metadataNotStored() async {
        let provider = ExtrinsicVersionProvider(
            chainRegistry: registry(runtime: MockCoderFactory()),
            metadataItemProvider: StubMetadataItemProvider(item: nil)
        )

        await #expect(throws: ExtrinsicVersionProviderError.self) {
            try await provider.getExtrinsicVersion(for: chainId, carrying: .resources)
        }
    }

    @Test("the core reads the version from the metadata the chain registry stored")
    func storedMetadataReachesTheCore() async {
        let noMetadataAtThatVersion = Data([0x00])
        let provider = ExtrinsicVersionProvider(
            chainRegistry: registry(runtime: MockCoderFactory()),
            metadataItemProvider: StubMetadataItemProvider(
                item: StubMetadataItem(version: 1, metadata: noMetadataAtThatVersion)
            )
        )

        let expected = ExtrinsicVersionError.Metadata(reason: "the runtime has no metadata at that version")
        await #expect(throws: expected) {
            try await provider.getExtrinsicVersion(for: chainId, carrying: .resources)
        }
    }

    @Test("the core is asked once per runtime version, and its answer becomes the app's version")
    func coreAskedOncePerRuntimeVersion() async throws {
        let runtime = MockCoderFactory()
        runtime.specVersion = 1
        let items = StubMetadataItemProvider(item: StubMetadataItem(version: 1, metadata: Data([0x01])))
        let core = StubCore(answers: [Data([0x01]): .v5(extensionVersion: 1), Data([0x02]): .v4])
        let provider = ExtrinsicVersionProvider(
            chainRegistry: registry(runtime: runtime),
            metadataItemProvider: items,
            versionForMetadata: core.answer
        )
        let signed = RequiredTransactionExtensions.installationRegistration

        let beforeUpgrade = [
            try await provider.getExtrinsicVersion(for: chainId, carrying: signed),
            try await provider.getExtrinsicVersion(for: chainId, carrying: signed)
        ]
        runtime.specVersion = 2
        items.item = StubMetadataItem(version: 2, metadata: Data([0x02]))
        let afterUpgrade = try await provider.getExtrinsicVersion(for: chainId, carrying: signed)

        #expect(beforeUpgrade == [.V5(extensionVersion: 1), .V5(extensionVersion: 1)])
        #expect(afterUpgrade == .V4)
        #expect(core.asked.map(\.metadata) == [Data([0x01]), Data([0x02])])
    }

    @Test("flows that differ only in signing each get the core's own answer")
    func signingReachesTheCore() async throws {
        let core = StubCore(answers: [Data([0x01]): .v4])
        let provider = ExtrinsicVersionProvider(
            chainRegistry: registry(runtime: MockCoderFactory()),
            metadataItemProvider: StubMetadataItemProvider(item: StubMetadataItem(version: 1, metadata: Data([0x01]))),
            versionForMetadata: core.answer
        )
        let alwaysSigned = RequiredTransactionExtensions(
            extensions: RequiredTransactionExtensions.coinage.extensions,
            signing: .always
        )

        _ = try await provider.getExtrinsicVersion(for: chainId, carrying: alwaysSigned)
        _ = try await provider.getExtrinsicVersion(for: chainId, carrying: .coinage)

        #expect(core.asked.map(\.required) == [alwaysSigned, .coinage])
    }
}

private extension ExtrinsicVersionProviderTests {
    func registry(runtime: MockCoderFactory?) -> MockChainRegistry {
        let runtimeProvider = MockRuntimeProvider()
        runtimeProvider.coderFactory = runtime

        let registry = MockChainRegistry()
        registry.runtimeProviders = [chainId: runtimeProvider]
        return registry
    }
}

private struct StubMetadataItem: RuntimeMetadataItemProtocol {
    let version: UInt32
    let metadata: Data
}

private final class StubMetadataItemProvider: RuntimeMetadataItemProviding, @unchecked Sendable {
    var item: RuntimeMetadataItemProtocol?
    private(set) var fetches = 0

    init(item: RuntimeMetadataItemProtocol?) {
        self.item = item
    }

    func createFetchWrapper(for _: ChainId) -> CompoundOperationWrapper<RuntimeMetadataItemProtocol?> {
        fetches += 1
        return .createWithResult(item)
    }
}

private final class StubCore: @unchecked Sendable {
    struct Question: Equatable {
        let metadata: Data
        let required: RequiredTransactionExtensions
    }

    struct UnknownMetadata: Error {}

    private let answers: [Data: ExtrinsicVersion]
    private(set) var asked: [Question] = []

    init(answers: [Data: ExtrinsicVersion]) {
        self.answers = answers
    }

    func answer(metadata: Data, required: RequiredTransactionExtensions) throws -> ExtrinsicVersion {
        asked.append(Question(metadata: metadata, required: required))
        guard let answer = answers[metadata] else { throw UnknownMetadata() }
        return answer
    }
}
