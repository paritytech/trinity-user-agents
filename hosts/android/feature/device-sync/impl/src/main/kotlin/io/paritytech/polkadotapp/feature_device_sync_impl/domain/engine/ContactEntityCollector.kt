package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.AddContactUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.RemoveContactUseCase
import javax.inject.Inject
import kotlin.time.Instant

class ContactEntityCollector @Inject constructor(
    private val addContactUseCase: AddContactUseCase,
    private val removeContactUseCase: RemoveContactUseCase,
    private val accountRepository: AccountRepository,
    private val syncFilter: DeviceSyncFilter,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntity> = listOfNotNull(
        collectChatsAdded(checkpoint),
        collectChatsRemoved(checkpoint),
    )

    // TODO: We filter contacts from Chat With Players inside syncFilter.isContactSyncable with Contact.isMultiDeviceChatSupported
    // TODO: but we have to filter messages from this contacts also
    private suspend fun collectChatsAdded(checkpoint: Instant): SyncEntity.ChatsAdded? {
        val walletAccount = accountRepository.getWalletAccount()
        val added = addContactUseCase.getEstablishedContactsAddedAfter(checkpoint)
            .filter { syncFilter.isContactSyncable(it, walletAccount) }
        return added.takeIf { it.isNotEmpty() }
            ?.let { contacts -> SyncEntity.ChatsAdded(contacts.map { it.accountId }) }
    }

    private suspend fun collectChatsRemoved(checkpoint: Instant): SyncEntity.ChatsRemoved? {
        val removed = removeContactUseCase.getRemovedContactsAfter(checkpoint)
        return removed.takeIf { it.isNotEmpty() }
            ?.let(SyncEntity::ChatsRemoved)
    }
}
