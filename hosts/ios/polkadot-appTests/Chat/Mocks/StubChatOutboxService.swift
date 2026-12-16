import MessageExchangeKit
import SubstrateSdk

@testable import polkadot_app

final class StubChatOutboxService: ChatOutboxServicing {
    var exchangeService: AnyMessageExchangeService<Chat.OpaqueMessage>?

    func setupCallCoordinator(_: CallCoordinating) {}
    func setContactsByAccountId(_: [AccountId: Chat.Contact]) {}
    func syncPendingRemoteMessages(_: [Chat.RemoteMessage], for _: MessageExchange.Peer) {}
    func schedulePendingMessages() {}

    func handleSentMessages(
        _: [Chat.RemoteMessage],
        to _: Chat.Contact,
        withError _: MessageExchange.OutgoingMessageError?
    ) {}

    func handleDeliveredMessages(
        _: [Chat.RemoteMessage],
        to _: Chat.Contact,
        withError _: MessageExchange.OutgoingMessageError?
    ) {}

    func handleCompactedMessages(
        compactedMessage _: Chat.RemoteMessage,
        originalMessages _: [Chat.RemoteMessage],
        for _: MessageExchange.Peer
    ) {}

    func sendPeerLeftMessage(to _: Chat.Contact, completion: @escaping () -> Void) {
        completion()
    }

    func sendDirectly(_: Chat.RemoteMessage, to _: AccountId) {}
}
