import Testing
import Foundation
@testable import polkadot_app
import KeyDerivation
import Products

/// The cached DotNs TLD guard, and the stack guard that personhood derivation sits behind.
@Suite("DotNs TLD resolution")
struct DotNsTldResolutionTests {
    /// `currentTldOrError()` is the guard that stops derivation against an unknown TLD: it returns
    /// the cached value when present and throws otherwise, instead of silently assuming `.dot`.
    @Test
    func currentTldOrErrorReturnsCachedValueOrThrows() throws {
        #expect(try StubDotNsTldProvider(tld: "ksm").currentTldOrError() == "ksm")
        #expect(throws: DotNsTldError.self) {
            try StubDotNsTldProvider(tld: nil).currentTldOrError()
        }
    }

    /// The repositories must refuse to vend personhood wallets/keys without a stack, which names
    /// the personhood id, while stack-independent pallet-context wallets stay available.
    @Test
    func repositoriesThrowForStackDependentAccessorsWithoutAStack() throws {
        let walletRepo = WalletManagerRepository(stack: nil)
        #expect(throws: TrUAPIBundledStack.Error.notOpened) { try walletRepo.main() }
        // Stack-independent accessors derive from fixed pallet-context paths and never fail.
        _ = walletRepo.resourcesAlias()

        let vrfRepo = BandersnatchManagerRepository(stack: nil)
        #expect(throws: TrUAPIBundledStack.Error.notOpened) { try vrfRepo.fullPerson() }
        #expect(throws: TrUAPIBundledStack.Error.notOpened) { try vrfRepo.litePerson() }
    }

    /// The main account is the user's identity, so the stack's personhood id must derive the same
    /// path the network suffix did: a different path is a different account.
    @Test
    func mainAccountPathOnPaseoMatchesTheSuffixDerivedPath() throws {
        let path = try WalletDerivationPath.main(in: TestStacks.paseoNextV2())

        #expect(path == "//product//peopl.paseo/0x0000000012e86013736c5498f050b03cdc16957dff0e422fb92ca77ec3ab168f")
    }

    /// Person keys are registered on chain, so the stack's personhood id must derive the same
    /// ring-VRF keys the `peopl.<suffix>` domain did.
    @Test
    func personKeysOnPaseoDeriveUnderThePeoplDomain() throws {
        let stack = try TestStacks.paseoNextV2()
        let entropyManager = FixedRootEntropyManager()

        let fullPerson = BandersnatchKeyManager.fullPerson(in: stack, entropyManager: entropyManager)
        let litePerson = BandersnatchKeyManager.litePerson(in: stack, entropyManager: entropyManager)

        #expect(try fullPerson.getMemberKey() == memberKey(domain: "peopl.paseo", index: 0, entropyManager))
        #expect(try litePerson.getMemberKey() == memberKey(domain: "peopl.paseo", index: 1, entropyManager))
    }
}

private extension DotNsTldResolutionTests {
    func memberKey(domain: String, index: UInt32, _ entropyManager: RootEntropyManaging) throws -> Data {
        try BandersnatchKeyManager(
            entropyDeriver: RingVrfEntropyDeriver(domain: domain, index: index),
            entropyManager: entropyManager
        ).getMemberKey()
    }
}
