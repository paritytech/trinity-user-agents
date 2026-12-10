import SubstrateSdk
@testable import polkadot_app

final class StubPushNotificationsCleaner: PushNotificationsCleaning {
    func cleanNotifications(for _: Chat.Id, messageIds _: [Chat.MessageId]) async throws {}

    func cleanNotifications(from _: Set<AccountId>) async {}
}
