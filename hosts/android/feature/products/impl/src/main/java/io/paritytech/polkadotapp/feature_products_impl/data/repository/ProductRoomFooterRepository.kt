package io.paritytech.polkadotapp.feature_products_impl.data.repository

import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.data.storage.ProductRoomFooterStorage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductRoomFooter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.truapi.ChatRoomFooterKind
import uniffi.truapi.ChatRoomFooterWrite
import uniffi.truapi.ProductId
import uniffi.truapi.chatRoomFooterWrite
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject

/**
 * The footer each product room shows. The core's chat room rules say which footers are stored: a room without one
 * shows the text input.
 *
 * One instance serves every chat extension and the chat menu, so a removed room drops its footer from what the open
 * chat shows as well as from storage. The footers are not in the database, so a room and its footer commit apart:
 * [clearIfRoomGone] lets a later delete or create of the same id finish the cleanup that an interrupted delete left.
 */
interface ProductRoomFooterRepository {
    fun observeFooter(productId: ProductId, room: ProductChatIdParameter): Flow<ProductRoomFooter>

    /**
     * Runs [action] while no other action of the same room runs. The create, the delete, the removal from the menu and
     * the footer change of a room each run their room write and their footer write in one action, so the footer that
     * one of them leaves matches the room it leaves. Actions of other rooms do not wait. Not reentrant: [action] must
     * not start another action of the same room.
     */
    suspend fun <R> withRoom(productId: ProductId, room: ProductChatIdParameter, action: suspend () -> R): R

    /** Throws [IOException] when the footers cannot be stored, and keeps the footers stored before. */
    suspend fun setFooter(productId: ProductId, room: ProductChatIdParameter, footer: ProductRoomFooter)

    /**
     * Removes the footer of [room] unless [roomExists] says the room is there, so a room created later under the same
     * id starts with the text input. It writes even when no footer is held, so it also clears what a failed write left
     * in storage. Throws [IOException] when the footers cannot be stored.
     */
    suspend fun clearIfRoomGone(productId: ProductId, room: ProductChatIdParameter, roomExists: suspend () -> Boolean)
}

class RealProductRoomFooterRepository @Inject constructor(
    private val storage: ProductRoomFooterStorage,
) : ProductRoomFooterRepository {
    private val footers = ConcurrentHashMap<ProductId, MutableStateFlow<Map<ProductChatIdParameter, ProductRoomFooter>>>()

    private val roomLocks = ConcurrentHashMap<Pair<ProductId, ProductChatIdParameter>, Mutex>()

    // The footers of a product are stored as one value, so writes for different rooms still go one at a time. A room
    // lock is always taken before this one, never after it.
    private val writeLock = Mutex()

    override fun observeFooter(productId: ProductId, room: ProductChatIdParameter): Flow<ProductRoomFooter> =
        footersOf(productId).map { rooms -> rooms[room] ?: ProductRoomFooter.TextInput }.distinctUntilChanged()

    override suspend fun <R> withRoom(productId: ProductId, room: ProductChatIdParameter, action: suspend () -> R): R =
        roomLocks.computeIfAbsent(productId to room) { Mutex() }.withLock { action() }

    override suspend fun setFooter(productId: ProductId, room: ProductChatIdParameter, footer: ProductRoomFooter) {
        writeLock.withLock {
            write(productId) { rooms ->
                when (chatRoomFooterWrite(footer.kind())) {
                    ChatRoomFooterWrite.CLEAR -> rooms - room
                    ChatRoomFooterWrite.STORE -> rooms + (room to footer)
                }
            }
        }
    }

    override suspend fun clearIfRoomGone(productId: ProductId, room: ProductChatIdParameter, roomExists: suspend () -> Boolean) {
        writeLock.withLock {
            if (!roomExists()) write(productId) { rooms -> rooms - room }
        }
    }

    // Publishes only what storage confirmed. A failed write can still change what storage reads back in this process
    // (SharedPreferences keeps the value in memory and a later write of another key can take it to disk), so the
    // footers stored before are written again and stay the ones shown. The write and its publication or restore run
    // in one block: a cancellation that lands after the commit cannot leave the published map behind storage.
    private suspend fun write(
        productId: ProductId,
        change: (Map<ProductChatIdParameter, ProductRoomFooter>) -> Map<ProductChatIdParameter, ProductRoomFooter>,
    ) {
        val state = footersOf(productId)
        val confirmed = state.value
        val updated = change(confirmed)
        val stored = withContext(Dispatchers.IO) {
            storage.write(productId, updated).also { stored ->
                if (stored) state.value = updated else storage.write(productId, confirmed)
            }
        }
        if (!stored) throw IOException("Cannot store the room footers of ${productId.value}")
    }

    private fun ProductRoomFooter.kind(): ChatRoomFooterKind = when (this) {
        ProductRoomFooter.TextInput -> ChatRoomFooterKind.TEXT_INPUT
        ProductRoomFooter.Empty -> ChatRoomFooterKind.EMPTY
        is ProductRoomFooter.Card -> ChatRoomFooterKind.CARD
    }

    private fun footersOf(productId: ProductId) =
        footers.computeIfAbsent(productId) { MutableStateFlow(storage.read(it)) }
}
