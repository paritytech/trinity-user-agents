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
        let envelope = try JSONDecoder().decode(SignedDescriptor.self, from: TrUAPIBundledStack.load().descriptor)
        let payload = try #require(Data(base64Encoded: envelope.payload))
        let descriptor = try JSONDecoder().decode(DescriptorTld.self, from: payload)

        #expect(BundledStackTldProvider().currentTld() == descriptor.tld)
    }

    /// `currentTldOrError()` is the guard that stops derivation against an unknown TLD: it returns
    /// the TLD when there is one and throws otherwise, instead of silently assuming `.dot`.
    @Test
    func currentTldOrErrorReturnsTheTldOrThrows() throws {
        #expect(try StubDotNsTldProvider(tld: "ksm").currentTldOrError() == "ksm")
        #expect(throws: DotNsTldError.self) {
            try StubDotNsTldProvider(tld: nil).currentTldOrError()
        }
    }

    /// The repositories must refuse to vend TLD-dependent wallets/keys when there is no TLD, while
    /// TLD-independent pallet-context wallets stay available.
    @Test
    func repositoriesThrowForTldDependentAccessorsWhenTldMissing() throws {
        let walletRepo = WalletManagerRepository(tldProvider: StubDotNsTldProvider(tld: nil))
        #expect(throws: DotNsTldError.self) { try walletRepo.main() }
        #expect(throws: DotNsTldError.self) { try walletRepo.depositWallet() }
        // TLD-independent accessors derive from fixed pallet-context paths and never fail.
        _ = walletRepo.resourcesAlias()

        let vrfRepo = BandersnatchManagerRepository(tldProvider: StubDotNsTldProvider(tld: nil))
        #expect(throws: DotNsTldError.self) { try vrfRepo.fullPerson() }
        #expect(throws: DotNsTldError.self) { try vrfRepo.litePerson() }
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

private struct SignedDescriptor: Decodable {
    let payload: String
}

private struct DescriptorTld: Decodable {
    let tld: String
}
