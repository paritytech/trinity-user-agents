package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductRoomRef
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.shareIn
import timber.log.Timber
import uniffi.truapi.NativeChatRefusal
import uniffi.truapi.NativeChatRefusedAction
import uniffi.truapi.NativeProductRoom
import uniffi.truapi.NativeProductRoomActionOutcome
import uniffi.truapi.NativeProductRoomObserver
import uniffi.truapi.NativeProductRoomWindow
import java.util.concurrent.ConcurrentHashMap

/**
 * The open windows of the rooms whose product keeps their messages. The core holds each window, pages it and applies
 * what the user does in it. A room is open while a screen collects its window, and closes when the last one stops, so
 * the core keeps the newest page for the next open and releases the product's Worker.
 */
internal class ProductKeptRooms(
    private val access: ProductChatStoreAccess,
    private val scope: CoroutineScope,
) {
    private val windows = ConcurrentHashMap<ProductRoomRef, Flow<NativeProductRoomWindow>>()
    private val openRooms = ConcurrentHashMap<ProductRoomRef, NativeProductRoom>()
    private val refusals = MutableSharedFlow<Pair<ProductRoomRef, NativeChatRefusal>>(extraBufferCapacity = REFUSAL_BUFFER)

    /** The windows of the room while the caller collects, the latest first after a burst. */
    fun windows(roomRef: ProductRoomRef): Flow<NativeProductRoomWindow> = windows.computeIfAbsent(roomRef) {
        openedWindows(roomRef).shareIn(scope, SharingStarted.WhileSubscribed(replayExpirationMillis = 0), replay = 1)
    }

    /** Each action the product of the room refuses from now on, as the store reports a refusal. */
    fun refusals(roomRef: ProductRoomRef): Flow<NativeChatRefusal> =
        refusals.filter { (ref, _) -> ref == roomRef }.map { (_, refusal) -> refusal }

    /** True when a screen shows the room and the core took the text. */
    suspend fun send(roomRef: ProductRoomRef, text: String, replyTo: ChatMessageId?): Boolean {
        val room = openRooms[roomRef] ?: return false
        report(roomRef, messageId = "", NativeChatRefusedAction.MESSAGE, room.sendText(text, replyTo))
        return true
    }

    suspend fun edit(roomRef: ProductRoomRef, messageId: ChatMessageId, text: String): Boolean {
        val room = openRooms[roomRef] ?: return false
        report(roomRef, messageId, NativeChatRefusedAction.EDIT, room.edit(messageId, text))
        return true
    }

    /** Places the user's reaction, replacing their other one, or removes it when the user has it. */
    suspend fun toggleReaction(roomRef: ProductRoomRef, messageId: ChatMessageId, emoji: String): Boolean {
        val room = openRooms[roomRef] ?: return false
        report(roomRef, messageId, NativeChatRefusedAction.REACTION, room.toggleReaction(messageId, emoji))
        return true
    }

    /** The user saw these messages. The core tells the product of the newest one when that is news. */
    fun markSeen(roomRef: ProductRoomRef, messageIds: List<ChatMessageId>): Boolean {
        val room = openRooms[roomRef] ?: return false
        room.markSeen(messageIds)
        return true
    }

    suspend fun loadOlder(roomRef: ProductRoomRef) {
        openRooms[roomRef]?.loadOlder()
    }

    suspend fun loadNewer(roomRef: ProductRoomRef) {
        openRooms[roomRef]?.loadNewer()
    }

    fun reload(roomRef: ProductRoomRef) {
        openRooms[roomRef]?.reload()
    }

    /** Pages until the window holds the message. False when no screen shows the room, or it has no such message. */
    suspend fun jumpTo(roomRef: ProductRoomRef, messageId: ChatMessageId): Boolean =
        openRooms[roomRef]?.jumpTo(messageId) ?: false

    private fun openedWindows(roomRef: ProductRoomRef): Flow<NativeProductRoomWindow> = callbackFlow {
        val observer = object : NativeProductRoomObserver {
            override fun onWindow(window: NativeProductRoomWindow) {
                trySend(window)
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
            channel.close()
            return@callbackFlow
        }
        openRooms[roomRef] = room
        awaitClose {
            openRooms.remove(roomRef, room)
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
    }
}
