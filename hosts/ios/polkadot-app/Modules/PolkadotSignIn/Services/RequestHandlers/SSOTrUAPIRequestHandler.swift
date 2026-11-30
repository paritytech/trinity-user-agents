import Foundation
import TrUAPIHost

struct SSOTrUAPIRequest: HostMessageIdentifiable {
    let message: SSORawHostMessage
    let session: any SSOPairedSessionServing

    var messageId: String { message.messageId }
}

final class SSOTrUAPIRequestHandler: SSORequestHandling {
    private let sender: any PolkadotHostMessageSending<SSORawHostMessage>
    private let disconnectApplier: SSORemoteDisconnectApplying
    private let rekeyApplier: SSORekeyApplying
    private let logger: LoggerProtocol

    init(
        sender: any PolkadotHostMessageSending<SSORawHostMessage>,
        disconnectApplier: SSORemoteDisconnectApplying,
        rekeyApplier: SSORekeyApplying,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.sender = sender
        self.disconnectApplier = disconnectApplier
        self.rekeyApplier = rekeyApplier
        self.logger = logger
    }

    func canHandle(_: SSOTrUAPIRequest) -> Bool {
        true
    }

    func handle(message request: SSOTrUAPIRequest, from host: PolkadotSignInHost) async {
        let messageId = request.messageId
        do {
            let outcome = try await request.session.answer(request.message.rawBytes)
            try await apply(outcome, from: host, messageId: messageId)
        } catch {
            logger.error("handlePairedSsoRequest error for \(messageId): \(error)")
        }
    }
}

private extension SSOTrUAPIRequestHandler {
    func apply(_ outcome: PairedSsoOutcome, from host: PolkadotSignInHost, messageId: String) async throws {
        switch outcome {
        case let .respond(messages):
            try await post(messages, to: host)
        case .disconnected:
            logger.info("Runtime disconnected for host \(host.name); running teardown")
            await disconnectApplier.applyDisconnect(from: host)
        case .ignored:
            logger.debug("Runtime ignored message \(messageId)")
        case let .ended(exit, messages):
            await postBeforeLeaving(messages, host: host)
            await applyEnd(exit, of: host)
        case let .rekeyed(messages, device):
            await postBeforeLeaving(messages, host: host)
            logger.info("Host \(host.name) moved to new session keys")
            await rekeyApplier.applyRekey(from: host, to: device)
        }
    }

    /// The core has already ended or moved the pairing, so the host is updated even when posting fails;
    /// a pairing host that missed a key change's answer sends it again on the replaced keys.
    func postBeforeLeaving(_ messages: [Data], host: PolkadotSignInHost) async {
        do {
            try await post(messages, to: host)
        } catch {
            logger.error("Failed to post the last messages to host \(host.name): \(error)")
        }
    }

    func applyEnd(_ exit: ResponderExit, of host: PolkadotSignInHost) async {
        switch exit {
        case .peerDisconnected, .expired, .revoked:
            logger.info("Pairing with host \(host.name) ended (\(exit)); running teardown")
            await disconnectApplier.applyDisconnect(from: host)
        case let .rekeyed(device):
            await rekeyApplier.applyRekey(from: host, to: device)
        case .subscriptionEnded:
            logger.warning("Unexpected end of the pairing with host \(host.name)")
        }
    }

    func post(_ messages: [Data], to host: PolkadotSignInHost) async throws {
        for rawBytes in messages {
            try await sender.postMessage(SSORawHostMessage(rawBytes: rawBytes), to: host)
        }
    }
}
