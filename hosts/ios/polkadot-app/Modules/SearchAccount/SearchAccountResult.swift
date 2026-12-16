import Foundation
import SubstrateSdk

struct SearchAccountResult {
    struct Contact {
        let username: String?
        let address: AccountAddress
        let isPeerLeft: Bool
    }

    let recent: [RecentContactModelWithUsername]
    let contacts: [Contact]
    let global: AccountSearchGlobal<Contact>
    let recentPeerLeftAccountIds: Set<AccountId>

    init(
        recent: [RecentContactModelWithUsername],
        contacts: [Contact],
        global: AccountSearchGlobal<Contact> = .loaded([]),
        recentPeerLeftAccountIds: Set<AccountId> = []
    ) {
        self.recent = recent
        self.contacts = contacts
        self.global = global
        self.recentPeerLeftAccountIds = recentPeerLeftAccountIds
    }
}
