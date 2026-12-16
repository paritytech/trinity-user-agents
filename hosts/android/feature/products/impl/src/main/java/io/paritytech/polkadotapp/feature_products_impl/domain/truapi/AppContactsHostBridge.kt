package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.parity.truapi.ContactsHostBridge
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.blake2b256
import io.paritytech.polkadotapp.feature_chats_api.domain.ContactDirectory
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Contact
import io.paritytech.polkadotapp.feature_chats_api.domain.model.hasEstablishedChat
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.runBlocking
import uniffi.truapi.HostContactLookup
import uniffi.truapi.HostContactMatches
import uniffi.truapi.HostContactPick
import uniffi.truapi.HostContactUsernames
import uniffi.truapi.ProductId
import javax.inject.Inject

/**
 * Resolves private contact handles, draws the picker and lists game usernames.
 *
 * Answers from the latest contact snapshot. Only before the first snapshot does
 * it query the store.
 */
class AppContactsHostBridge @Inject constructor(
    private val directory: ContactDirectory,
    private val picks: TrUAPIContactPicks,
) : ContactsHostBridge {
    private val lock = Any()
    private var accounts: List<AccountId>? = null
    private val indexes = mutableMapOf<DataByteArray, Map<DataByteArray, ByteArray>>()

    /** Usernames of the unblocked contacts with an established chat, from the latest snapshot. */
    private var usernames: List<String>? = null

    /** Take the latest contacts. */
    internal fun update(contacts: List<Contact>) = synchronized(lock) {
        val current = contacts.map { it.accountId }
        if (accounts != current) {
            accounts = current
            indexes.clear()
        }
        usernames = contacts.usernames()
    }

    override fun contacts(lookup: HostContactLookup): HostContactMatches {
        val key = lookup.handleKey.toDataByteArray()
        val index = handleIndex(key, lookup.handleKey)
        return HostContactMatches(accounts = lookup.handles.map { index[it.toDataByteArray()] })
    }

    private fun handleIndex(key: DataByteArray, handleKey: ByteArray): Map<DataByteArray, ByteArray> {
        val snapshot = synchronized(lock) {
            indexes[key]?.let { return it }
            accounts
        }
        val current = snapshot ?: runBlocking { directory.getContacts().map { it.accountId } }
        val byHandle = current.associate { account ->
            contactHandle(handleKey, account.value).toDataByteArray() to account.value
        }
        synchronized(lock) {
            if (snapshot != null && accounts === snapshot) {
                if (indexes.size >= MAX_HANDLE_INDEXES) indexes.clear()
                indexes[key] = byHandle
            }
        }
        return byHandle
    }

    /**
     * Opens the picker and answers with the person the user named. A contact
     * list with nobody in it answers `NoContacts` without a sheet, because a
     * picker offering no one is a dead end the user has to back out of.
     */
    override suspend fun pickContact(productId: ProductId): HostContactPick {
        val options = directory.getContacts().map { contact ->
            ContactPickOption(
                account = contact.accountId.value,
                displayName = contact.username,
            )
        }

        if (options.isEmpty()) return HostContactPick.NoContacts

        val picked = picks.ask(ContactPickRequest(productId, options))
            ?: return HostContactPick.Dismissed

        return HostContactPick.Picked(picked.account)
    }

    /**
     * The usernames of the unblocked contacts the user has an established chat
     * with, as stored with each contact. A contact with a pending chat request
     * is left out, though the picker still offers it. Only before the first
     * snapshot does it fetch, blocking the caller, and it does not keep what it
     * read, so a list with no snapshot behind it cannot go stale.
     */
    override fun contactUsernames(productId: ProductId): HostContactUsernames {
        val snapshot = synchronized(lock) { usernames }
        val current = snapshot ?: runBlocking { directory.getContacts().usernames() }
        return HostContactUsernames.Listed(current)
    }

    private fun List<Contact>.usernames(): List<String> =
        filter { it.hasEstablishedChat() }.mapNotNull { it.username?.takeIf(String::isNotEmpty) }

    /** Keeps the snapshot current and reports removed or blocked contacts. */
    fun contactRemovals(): Flow<Unit> = directory.observeContacts().onEach(::update).contactRemovals()
}

private const val MAX_HANDLE_INDEXES = 16

internal fun contactHandle(handleKey: ByteArray, account: ByteArray): ByteArray =
    account.blake2b256(key = handleKey)

internal fun Flow<List<Contact>>.contactRemovals(): Flow<Unit> = flow {
    var known: Set<AccountId>? = null
    collect { contacts ->
        val current = contacts.mapTo(HashSet()) { it.accountId }
        val previous = known
        known = current
        if (previous != null && !current.containsAll(previous)) emit(Unit)
    }
}
