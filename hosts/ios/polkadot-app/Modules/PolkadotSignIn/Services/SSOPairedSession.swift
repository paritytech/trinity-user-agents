import Foundation
import TrUAPIHost

/// One paired host's SSO session, served by the core with its pairing limits and key changes.
protocol SSOPairedSessionServing: Sendable {
    func handleControl(_ message: Data) throws -> SsoRequestOutcome?
    func answer(_ message: Data) async throws -> PairedSsoOutcome
}

struct SSOPairedSession: SSOPairedSessionServing {
    let runtime: TrUAPIHostRuntime
    let service: SsoAccountHolderService
    let peer: PairedSsoPeer

    func handleControl(_ message: Data) throws -> SsoRequestOutcome? {
        try service.handleSsoControl(message: message)
    }

    func answer(_ message: Data) async throws -> PairedSsoOutcome {
        try await runtime.handlePairedSsoRequest(service: service, peer: peer, message: message)
    }
}
