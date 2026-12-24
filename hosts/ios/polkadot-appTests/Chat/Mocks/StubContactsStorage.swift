import Operation_iOS
import SubstrateSdk

@testable import polkadot_app

struct StubContactsStorage: ContactsLocalStorageServicing {
    let contact: Chat.Contact?

    func getContact(by _: AccountId) -> BaseOperation<Chat.Contact?> {
        ClosureOperation<Chat.Contact?> { contact }
    }

    func getContacts(by _: [AccountId]) -> BaseOperation<[Chat.Contact]> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func getContact(byPushId _: String) -> CompoundOperationWrapper<Chat.Contact?> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func getEstablishedContacts() -> BaseOperation<[Chat.Contact]> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func updateOugoingSettings(_: [Chat.ContactOutgoingSettings]) -> BaseOperation<Void> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func updateVoIPOugoingSettings(_: [Chat.VoIPContactOutgoingSettings]) -> BaseOperation<Void> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func updateIncomingSettings(_: [Chat.ContactIncomingSettings]) -> BaseOperation<Void> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func updateVoIPIncomingSettings(_: [Chat.VoIPContactIncomingSettings]) -> BaseOperation<Void> {
        fatalError("Not used by ContactChatSubmitter")
    }

    func updateDeviceSettings(_: [Chat.ContactDeviceSettings]) -> BaseOperation<Void> {
        fatalError("Not used by ContactChatSubmitter")
    }
}
