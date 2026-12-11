package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.AddContactUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.RemoveContactUseCase
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.ChatIdScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncEntityScale
import javax.inject.Inject
import kotlin.time.Instant

class ContactEntityCollector @Inject constructor(
    private val addContactUseCase: AddContactUseCase,
    private val removeContactUseCase: RemoveContactUseCase,
    private val accountRepository: AccountRepository,
    private val syncFilter: DeviceSyncFilter,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntityScale> = listOfNotNull(
        collectChatsAdded(checkpoint),
        collectChatsRemoved(checkpoint),
    )

    // TODO: We filter contacts from Chat With Players inside syncFilter.isContactSyncable with Contact.isMultiDeviceChatSupported
    // TODO: but we have to filter messages from this contacts also
    private suspend fun collectChatsAdded(checkpoint: Instant): SyncEntityScale.ChatsAdded? {
        val walletAccount = accountRepository.getWalletAccount()
        val added = addContactUseCase.getEstablishedContactsAddedAfter(checkpoint)
            .filter { syncFilter.isContactSyncable(it, walletAccount) }
        return added.takeIf { it.isNotEmpty() }
            ?.let { contacts -> SyncEntityScale.ChatsAdded(contacts.map { ChatIdScale.Contact(it.accountId.value) }) }
    }

    private suspend fun collectChatsRemoved(checkpoint: Instant): SyncEntityScale.ChatsRemoved? {
        val removed = removeContactUseCase.getRemovedContactsAfter(checkpoint)
        return removed.takeIf { it.isNotEmpty() }
            ?.let { ids -> SyncEntityScale.ChatsRemoved(ids.map { ChatIdScale.Contact(it.value) }) }
    }
}
