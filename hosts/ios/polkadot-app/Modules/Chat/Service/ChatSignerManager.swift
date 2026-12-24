import Foundation
import StatementStore
import Keystore_iOS
import NovaCrypto
import KeyDerivation
import Products
import SubstrateSdk
import TrUAPIHost

protocol ChatPeerStatementSignerManaging: StatementStoreSignerManaging {
    func makeSigner(with peerAccountId: AccountId) throws -> StatementStoreSigning
    func statementSignerKeyId(with peerAccountId: AccountId) throws -> String
}

/// One-shot notification-funded accounts: a fresh account per request (or acceptance) and period,
/// so nothing on chain links it to us or to another request.
protocol ChatRequestSignerManaging {
    func makeChatRequestSigner(for requestId: String, period: UInt32) throws -> StatementStoreSigning
    func makeChatAcceptanceSigner(for requestId: String, period: UInt32) throws -> StatementStoreSigning
}

final class ChatSignerManager {
    let entropyManager: RootEntropyManaging
    let stack: Stack

    init(
        entropyManager: RootEntropyManaging = RootEntropyManager.shared,
        stack: Stack = TrUAPIBundledStack.stack
    ) {
        self.entropyManager = entropyManager
        self.stack = stack
    }
}

extension ChatSignerManager: ChatPeerStatementSignerManaging {
    func makeSigner(for signerKeyId: String) throws -> StatementStoreSigning {
        let keypairFactory = WalletMnemonicKeypairFactory(derivationPath: signerKeyId, entropyManager: entropyManager)

        let keypair = try keypairFactory.deriveKeypair()

        let publicKey = try SNPublicKey(rawData: keypair.publicKey().rawData())
        let privateKey = try SNPrivateKey(rawData: keypair.privateKey().rawData())

        return StatementStoreKeypairSigner(keypair: SNKeypair(privateKey: privateKey, publicKey: publicKey))
    }

    func makeSigner(with peerAccountId: AccountId) throws -> StatementStoreSigning {
        try makeSigner(for: statementSignerKeyId(with: peerAccountId))
    }

    func statementSignerKeyId(with peerAccountId: AccountId) throws -> String {
        try ChatKeyPaths.statement(stack: stack, peerAccountId: peerAccountId)
    }
}

extension ChatSignerManager: ChatRequestSignerManaging {
    func makeChatRequestSigner(for requestId: String, period: UInt32) throws -> StatementStoreSigning {
        try makeSigner(for: ChatKeyPaths.request(requestId: requestId, period: period))
    }

    func makeChatAcceptanceSigner(for requestId: String, period: UInt32) throws -> StatementStoreSigning {
        try makeSigner(for: ChatKeyPaths.accept(requestId: requestId, period: period))
    }
}
