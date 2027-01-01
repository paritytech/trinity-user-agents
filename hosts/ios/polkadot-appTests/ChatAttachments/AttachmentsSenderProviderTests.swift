import Foundation
import Testing
@testable import polkadot_app

struct AttachmentsSenderProviderTests {
    private let entropyManager = FixedRootEntropyManager()

    @Test func uploadsFromSharedChatHopAccount() async throws {
        let wallet = try await makeProvider().getWallet()

        #expect(try wallet.getRawPublicKey() == account(at: ChatKeyPaths.hop(stack: TestStacks.polkadot())))
    }
}

private extension AttachmentsSenderProviderTests {
    func makeProvider() throws -> AttachmentsSenderProvider {
        try AttachmentsSenderProvider(
            entropyManager: entropyManager,
            stack: TestStacks.polkadot()
        )
    }

    func account(at path: String) throws -> Data {
        try ChatSignerManager(entropyManager: entropyManager).makeSigner(for: path).accountId
    }
}
