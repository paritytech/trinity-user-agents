import Foundation
import SubstrateSdk
import SubstrateSdkExt

struct RecipientViewModel: Hashable {
    let accountType: SearchAccountViewModel.AccountType
    let recentContactID: String
    let isPeerLeft: Bool
}

protocol RecipientViewModelFactoryProtocol {
    func createRecentContacts(
        from contacts: [RecentContactModelWithUsername],
        peerLeftAccountIds: Set<AccountId>
    ) -> [RecipientViewModel]
}

final class RecipientViewModelFactory: RecipientViewModelFactoryProtocol {
    func createRecentContacts(
        from contacts: [RecentContactModelWithUsername],
        peerLeftAccountIds: Set<AccountId>
    ) -> [RecipientViewModel] {
        contacts.compactMap { item in
            guard
                let chainFormat = item.chainAsset?.chain.chainFormat,
                let accountAddress = try? item.recentContact.accountID.toAddress(using: chainFormat)
            else {
                return nil
            }

            let accountType: SearchAccountViewModel.AccountType =
                if let username = item.username,
                !username.value.isEmpty {
                    .username(username.value, accountAddress)
                } else {
                    .accountAddress(accountAddress)
                }

            return RecipientViewModel(
                accountType: accountType,
                recentContactID: item.recentContact.identifier,
                isPeerLeft: peerLeftAccountIds.contains(item.recentContact.accountID)
            )
        }
    }
}
