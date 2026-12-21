package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductRoomRef
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.shareIn
import kotlinx.coroutines.plus
import timber.log.Timber
import uniffi.truapi.NativeChatRefusal
import uniffi.truapi.NativeChatRefusedAction
import uniffi.truapi.NativeProductRoom
import uniffi.truapi.NativeProductRoomActionOutcome
import uniffi.truapi.NativeProductRoomEdge
import uniffi.truapi.NativeProductRoomObserver
import uniffi.truapi.NativeProductRoomReadiness
import uniffi.truapi.NativeProductRoomWindow

/**
 * The open windows of the rooms whose product keeps their messages. The core holds each window, pages it and applies
 * what the user does in it. A room is open while a screen collects its window, and closes when the last one stops, so
 * the core keeps the newest page for the next open and releases the product's Worker.
 */
internal class ProductKeptRooms(
    private val access: ProductChatStoreAccess,
    private val scope: CoroutineScope,
) {
    private val windows = mutableMapOf<ProductRoomRef, SharedWindow>()
    private val refusals = MutableSharedFlow<Pair<ProductRoomRef, NativeChatRefusal>>(extraBufferCapacity = REFUSAL_BUFFER)

    private inner class SharedWindow(roomRef: ProductRoomRef) {
        val lifetime = Job(scope.coroutineContext[Job])
        val updates = openedWindows(roomRef, this).shareIn(scope + lifetime, SharingStarted.Lazily, replay = 1)
        var collectors = 0
        var room: NativeProductRoom? = null
    }

    fun windows(roomRef: ProductRoomRef): Flow<NativeProductRoomWindow> = flow {
        val window = synchronized(windows) {
            windows.getOrPut(roomRef) { SharedWindow(roomRef) }.also { it.collectors++ }
        }
        try {
            emitAll(window.updates)
        } finally {
            val last = synchronized(windows) {
                window.collectors--
                window.collectors == 0 && windows.remove(roomRef, window)
            }
            if (last) window.lifetime.cancel()
        }
    }

    private fun openRoom(roomRef: ProductRoomRef): NativeProductRoom? = synchronized(windows) { windows[roomRef]?.room }

    /** Each action the product of the room refuses from now on, as the store reports a refusal. */
    fun refusals(roomRef: ProductRoomRef): Flow<NativeChatRefusal> =
        refusals.filter { (ref, _) -> ref == roomRef }.map { (_, refusal) -> refusal }

    /** How the product took the text, or null when no screen shows the room. */
    suspend fun send(roomRef: ProductRoomRef, text: String, replyTo: ChatMessageId?): NativeProductRoomActionOutcome? =
        act(roomRef, messageId = "", NativeChatRefusedAction.MESSAGE) { it.sendText(text, replyTo) }

    /** How the product took the edit, or null when no screen shows the room. */
    suspend fun edit(roomRef: ProductRoomRef, messageId: ChatMessageId, text: String): NativeProductRoomActionOutcome? =
        act(roomRef, messageId, NativeChatRefusedAction.EDIT) { it.edit(messageId, text) }

    /** Deletes a message of the user once the product takes the delete. False when no screen shows the room. */
    suspend fun delete(roomRef: ProductRoomRef, messageId: ChatMessageId): Boolean =
        act(roomRef, messageId, NativeChatRefusedAction.DELETE) { it.delete(messageId) } != null

    /** Places the user's reaction, replacing their other one, or removes it when the user has it. */
    suspend fun toggleReaction(roomRef: ProductRoomRef, messageId: ChatMessageId, emoji: String): Boolean =
        act(roomRef, messageId, NativeChatRefusedAction.REACTION) { it.toggleReaction(messageId, emoji) } != null

    /** Tells the user that [action] did not reach the product: no screen had the room open. */
    fun refuseUnopened(roomRef: ProductRoomRef, messageId: ChatMessageId, action: NativeChatRefusedAction) {
        report(roomRef, messageId, action, NativeProductRoomActionOutcome.Refused(reason = null))
    }

    /** The user saw these messages. The core tells the product of the newest one when that is news. */
    fun markSeen(roomRef: ProductRoomRef, messageIds: List<ChatMessageId>): Boolean =
        withOpenRoom(roomRef) { it.markSeen(messageIds) } != null

    suspend fun loadOlder(roomRef: ProductRoomRef) {
        withOpenRoom(roomRef) { it.loadOlder() }
    }

    suspend fun loadNewer(roomRef: ProductRoomRef) {
        withOpenRoom(roomRef) { it.loadNewer() }
    }

    fun reload(roomRef: ProductRoomRef) {
        withOpenRoom(roomRef) { it.reload() }
    }

    /** Pages until the window holds the message. False when no screen shows the room, or it has no such message. */
    suspend fun jumpTo(roomRef: ProductRoomRef, messageId: ChatMessageId): Boolean =
        withOpenRoom(roomRef) { it.jumpTo(messageId) } ?: false

    /**
     * The refusal of an action reaches the screens only while the room the user acted in is still open: a room that
     * closed and opened again meanwhile shows its window as it is now, not a late notice.
     */
    private suspend fun act(
        roomRef: ProductRoomRef,
        messageId: ChatMessageId,
        action: NativeChatRefusedAction,
        call: suspend (NativeProductRoom) -> NativeProductRoomActionOutcome,
    ): NativeProductRoomActionOutcome? {
        val room = openRoom(roomRef) ?: return null
        val outcome = onOpenRoom(room) { call(it) } ?: return null
        if (openRoom(roomRef) !== room) return NativeProductRoomActionOutcome.Unknown
        report(roomRef, messageId, action, outcome)
        return outcome
    }

    /** [call] on the open room, or null when none is open. A room the last screen closes meanwhile counts as none. */
    private inline fun <T> withOpenRoom(roomRef: ProductRoomRef, call: (NativeProductRoom) -> T): T? =
        openRoom(roomRef)?.let { room -> onOpenRoom(room, call) }

    private inline fun <T> onOpenRoom(room: NativeProductRoom, call: (NativeProductRoom) -> T): T? =
        try {
            call(room)
        } catch (error: CancellationException) {
            throw error
        } catch (error: IllegalStateException) {
            Timber.w(error, "Product room closed while the user acted")
            null
        }

    private fun openedWindows(roomRef: ProductRoomRef, window: SharedWindow): Flow<NativeProductRoomWindow> = callbackFlow {
        // The core can show a window before it hands over the room. The screen sees it once the room takes actions,
        // so its first seen marks are not lost.
        val gate = Any()
        var opened = false
        var held: NativeProductRoomWindow? = null
        val observer = object : NativeProductRoomObserver {
            override fun onWindow(window: NativeProductRoomWindow) {
                synchronized(gate) {
                    if (opened) trySend(window) else held = window
                }
            }

            override fun onClosed() {
                channel.close()
            }
        }
        val room = try {
            access.awaitStore()?.openProductRoom(roomRef.productId, roomRef.roomId, observer)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            Timber.w(error, "Rust chat store could not open a product room")
            null
        }
        if (room == null) {
            // The feed shows an empty room instead of waiting for good.
            trySend(UNAVAILABLE_WINDOW)
            channel.close()
            return@callbackFlow
        }
        synchronized(windows) { window.room = room }
        synchronized(gate) {
            opened = true
            held?.let { trySend(it) }
        }
        awaitClose {
            synchronized(windows) { window.room = null }
            room.closeRoom()
            room.close()
        }
    }.conflate()

    /** An unknown outcome shows nothing: the product's next feed update shows what it did. */
    private fun report(roomRef: ProductRoomRef, messageId: ChatMessageId, action: NativeChatRefusedAction, outcome: NativeProductRoomActionOutcome) {
        if (outcome !is NativeProductRoomActionOutcome.Refused) return
        refusals.tryEmit(roomRef to NativeChatRefusal(messageId = messageId, action = action, reason = outcome.reason))
    }

    private companion object {
        const val REFUSAL_BUFFER = 8
        val UNAVAILABLE_WINDOW = NativeProductRoomWindow(
            messages = emptyList(),
            older = NativeProductRoomEdge.END,
            newer = NativeProductRoomEdge.END,
            readiness = NativeProductRoomReadiness.UNAVAILABLE,
        )
    }
}
