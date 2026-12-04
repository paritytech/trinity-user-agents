import Foundation
import TrUAPIHost

protocol SSOPairingRecording: Sendable {
    /// Record a new pairing before its handshake is answered, since the pairing host may send as soon as it
    /// reads the answer. Throws when the pairing cannot be served, which fails the handshake.
    func recordPairing(statementAccountId: Data, encryptionPublicKey: Data) async throws
}

enum SSOPairingRecordError: Error {
    case pairingEnded(ResponderExit)
}

/// Records pairings in the TrUAPI core, which serves only keys it has a record of once its records are
/// older than a pairing's lifetime.
struct TrUAPIPairingRecorder: SSOPairingRecording {
    let runtimeProvider: TrUAPIHostRuntimeProviding

    func recordPairing(statementAccountId: Data, encryptionPublicKey: Data) async throws {
        let peer = PairedSsoPeer(statementAccountId: statementAccountId, encryptionPublicKey: encryptionPublicKey)
        if let exit = try await runtimeProvider.sharedRuntime().recordPairing(peer: peer) {
            throw SSOPairingRecordError.pairingEnded(exit)
        }
    }
}
