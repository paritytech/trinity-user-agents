import Testing
import Foundation
@testable import polkadot_app
import KeyDerivation
import Keystore_iOS
import Products
import SubstrateSdk

/// Built-in accounts and personhood keys derive under the TLD of the stack the build runs, never under
/// a hardcoded `.dot`.
@Suite("DotNs TLD resolution")
struct DotNsTldResolutionTests {
    /// Accounts and product names hang off the TLD, so the app takes it from the stack its build bundles,
    /// which is the stack the core runs, and from nowhere else.
    @Test
    func theTldIsTheBundledStacksOwn() throws {
        let bundled = try TrUAPIBundledStack.load().descriptor
        var plain = bundled
        if let payload = try JSONDecoder().decode(StackDocument.self, from: bundled).payload {
            plain = try #require(Data(base64Encoded: payload))
        }
        let descriptor = try JSONDecoder().decode(DescriptorTld.self, from: plain)

        #expect(TrUAPIBundledStack.tld == descriptor.tld)
    }

    /// End-to-end proof that the TLD flows into real key material: two TLDs over the same root
    /// entropy derive different main accounts and different personhood member keys. Also exercises
    /// the shared repository mocks.
    @Test
    func differentTldsDeriveDifferentKeyMaterial() throws {
        let entropyManager = try makeEntropyManager()

        let dotMain = try MockWalletManagerRepository(tld: "dot", entropyManager: entropyManager)
            .main().getRawPublicKey()
        let testnetMain = try MockWalletManagerRepository(tld: "testnet", entropyManager: entropyManager)
            .main().getRawPublicKey()
        #expect(dotMain != testnetMain)

        let dotMember = try MockBandersnatchManagerRepository(tld: "dot", entropyManager: entropyManager)
            .fullPerson().getMemberKey()
        let testnetMember = try MockBandersnatchManagerRepository(tld: "testnet", entropyManager: entropyManager)
            .fullPerson().getMemberKey()
        #expect(dotMember != testnetMember)
    }
}

private extension DotNsTldResolutionTests {
    func makeEntropyManager() throws -> RootEntropyManaging {
        let manager = RootEntropyManager(
            keychain: InMemoryKeychain(),
            installationKeyIdStore: MockInstallationKeyIdStore()
        )
        try manager.createRootEntropy(Data.randomOrError(of: 32))
        return manager
    }
}

private struct StackDocument: Decodable {
    let payload: String?
}

private struct DescriptorTld: Decodable {
    let tld: String
}
