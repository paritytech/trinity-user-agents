@testable import polkadot_app
import Foundation

/// Stands in for the claim that makes the wallet and registers the name; records each claim and each save.
final class RecordingUsernameClaimer: ClaimUsernameInteractorInputProtocol, @unchecked Sendable {
    struct ClaimFailed: Error {}

    private let lock = NSLock()
    private var recordedClaims: [Username] = []
    private var recordedSaves: [Username] = []
    private var failuresLeft: Int
    /// Runs as each claim starts, where a real claim makes the wallet.
    private let onClaim: () -> Void

    init(failures: Int = 0, onClaim: @escaping () -> Void = {}) {
        failuresLeft = failures
        self.onClaim = onClaim
    }

    var claims: [Username] { lock.withLock { recordedClaims } }
    var saves: [Username] { lock.withLock { recordedSaves } }

    var metadata: UsernameMetadata { .default }

    func check(username _: Username) async throws -> UsernameAvailableType {
        .available(digits: [])
    }

    func claim(username: Username) async throws -> Username {
        let fails = lock.withLock {
            recordedClaims.append(username)
            defer { failuresLeft = max(0, failuresLeft - 1) }
            return failuresLeft > 0
        }
        onClaim()
        if fails {
            throw ClaimFailed()
        }
        return username
    }

    func save(username: Username) async {
        lock.withLock { recordedSaves.append(username) }
    }
}
