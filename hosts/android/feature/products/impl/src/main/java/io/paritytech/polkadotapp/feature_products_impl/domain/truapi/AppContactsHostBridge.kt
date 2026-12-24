package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.parity.truapi.ContactsHostBridge
import io.paritytech.polkadotapp.feature_chats_api.domain.ContactDirectory
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Contact
import io.paritytech.polkadotapp.feature_chats_api.domain.model.hasEstablishedChat
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.runBlocking
import uniffi.truapi.HostContactPick
import uniffi.truapi.HostContactUsernames
import uniffi.truapi.ProductId
import javax.inject.Inject

/**
 * Draws the picker and lists contact usernames. No account leaves the host: a
 * product gets 32 bytes for the one person the user picked, and the game
 * product gets usernames only.
 *
 * Answers from the latest contact snapshot. Only before the first snapshot does
 * it query the store.
 */
class AppContactsHostBridge @Inject constructor(
    private val directory: ContactDirectory,
    private val picks: TrUAPIContactPicks,
) : ContactsHostBridge {
    private val lock = Any()

    /** Usernames of the unblocked contacts with an established chat, from the latest snapshot. */
    private var usernames: List<String>? = null

    /** Take the latest contacts. */
    internal fun update(contacts: List<Contact>) = synchronized(lock) {
        usernames = contacts.usernames()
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

    /** Collects the contact directory so the usernames snapshot stays current. */
    fun observeContacts(): Flow<Unit> = directory.observeContacts()
        .onEach(::update)
        .map { }
}
