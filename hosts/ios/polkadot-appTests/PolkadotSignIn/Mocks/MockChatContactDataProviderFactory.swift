@testable import polkadot_app
import AsyncExtensions
import CoreData
import Foundation
import Foundation_iOS
import MessageExchangeKit
import Operation_iOS
import SubstrateSdk

final class MockChatContactDataProviderFactory: ChatContactDataProviderMaking {
    private var contactUpdates: [([Chat.Contact]) -> Void] = []

    /// Hands a snapshot to every contacts subscriber so far, including one that has been released.
    func deliver(_ contacts: [Chat.Contact]) {
        contactUpdates.forEach { $0(contacts) }
    }

    func createAllContactsProvider() -> StreamableProvider<Chat.Contact> {
        fatalError("Not used in device sync tests")
    }

    func subscribeContactsSnapshot(
        for _: NSPredicate?,
        deliverOn _: DispatchQueue,
        update: @escaping ([Chat.Contact]) -> Void,
        failure _: @escaping (Error) -> Void
    ) -> AnyObject {
        contactUpdates.append(update)
        return MockSnapshotSubscription()
    }

    func subscribeChatsSnapshot(
        for _: NSPredicate?,
        deliverOn _: DispatchQueue,
        update _: @escaping ([Chat.LocalModel]) -> Void,
        failure _: @escaping (Error) -> Void
    ) -> AnyObject {
        MockSnapshotSubscription()
    }
}
