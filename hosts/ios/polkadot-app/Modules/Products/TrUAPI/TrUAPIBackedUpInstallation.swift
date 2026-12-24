import Coinage
import Foundation

/// The installation the core derives NFT purse item keys under, once Coinage has backed it up, so a
/// reinstall can find the keys from the seed. The core outlives Dashboard sessions, so a call made while
/// no session is attached, or cut off by a detach, waits for the next one.
final class TrUAPIBackedUpInstallation: Sendable {
    private let slot = DashboardSessionSlot<any CoinageBackedUpInstallationProviding>()

    func attach(_ provider: any CoinageBackedUpInstallationProviding) {
        slot.attach(provider)
    }

    func detach() {
        slot.detach()
    }

    func cancelWaitingCalls() {
        slot.cancelWaits()
    }

    func installationId() async throws -> Data {
        while true {
            try Task.checkCancellation()
            let attachment = try await slot.next()
            let installationId = try await slot.whileAttached(attachment) {
                try await attachment.value.backedUpInstallation().value
            }
            if let installationId { return installationId }
        }
    }
}
