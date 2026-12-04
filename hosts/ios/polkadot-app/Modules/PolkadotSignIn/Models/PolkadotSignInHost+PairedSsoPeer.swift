import Foundation
import TrUAPIHost

extension PolkadotSignInHost {
    var pairedSsoPeer: PairedSsoPeer {
        PairedSsoPeer(statementAccountId: accountId, encryptionPublicKey: publicKey)
    }

    /// This host on `peer`'s keys, keeping how it is shown.
    func onKeys(of peer: PairedSsoPeer) -> PolkadotSignInHost {
        PolkadotSignInHost(
            accountId: peer.statementAccountId,
            publicKey: peer.encryptionPublicKey,
            name: name,
            iconUrl: iconUrl
        )
    }
}
