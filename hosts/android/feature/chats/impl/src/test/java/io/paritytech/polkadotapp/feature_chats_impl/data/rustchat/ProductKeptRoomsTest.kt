package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductRoomRef
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.NativeChatRefusal
import uniffi.truapi.NativeChatRefusedAction
import uniffi.truapi.NativeChatStore
import uniffi.truapi.NativeProductRoom
import uniffi.truapi.NativeProductRoomActionOutcome
import uniffi.truapi.NativeProductRoomEdge
import uniffi.truapi.NativeProductRoomObserver
import uniffi.truapi.NativeProductRoomReadiness
import uniffi.truapi.NativeProductRoomWindow
import uniffi.truapi.ProductId

/**
 * A room whose product keeps its messages is open while a screen shows it: the core keeps its newest page and holds
 * the product's Worker only for that long, and the user's actions reach only an open room.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ProductKeptRoomsTest {
    private val productId = ProductId.parse("kept.dot").getOrThrow()
    private val roomRef = ProductRoomRef(productId, "conversation", productChatExtensionId(productId))
    private val room = mockk<NativeProductRoom>(relaxed = true)
    private val store = mockk<NativeChatStore>()
    private val access = mockk<ProductChatStoreAccess> { coEvery { awaitStore() } returns store }
    private val observers = mutableListOf<NativeProductRoomObserver>()

    init {
        coEvery { store.openProductRoom(productId, "conversation", any()) } answers {
            observers += thirdArg<NativeProductRoomObserver>()
            room
        }
    }

    @Test
    fun `the room stays open while any screen shows it and closes after the last one`() = runTest {
        val rooms = ProductKeptRooms(access, backgroundScope)
        val windows = mutableListOf<NativeProductRoomWindow>()
        val first = backgroundScope.launch { rooms.windows(roomRef).collect { windows += it } }
        val second = backgroundScope.launch { rooms.windows(roomRef).collect {} }
        runCurrent()
        observers.single().onWindow(EMPTY_WINDOW)
        runCurrent()

        assertEquals(listOf(EMPTY_WINDOW), windows)
        assertTrue(rooms.markSeen(roomRef, listOf("m1")))
        verify { room.markSeen(listOf("m1")) }

        first.cancel()
        runCurrent()
        verify(exactly = 0) { room.closeRoom() }
        second.cancel()
        runCurrent()

        verify(exactly = 1) {
            room.closeRoom()
            room.close()
        }
        coVerify(exactly = 1) { store.openProductRoom(productId, "conversation", any()) }
        assertFalse("a closed room takes no action", rooms.markSeen(roomRef, listOf("m1")))
    }

    @Test
    fun `the last collector releases the sharing job and a saved flow reuses the next open`() = runTest {
        val rooms = ProductKeptRooms(access, backgroundScope)
        val parent = checkNotNull(backgroundScope.coroutineContext[Job])
        val saved = rooms.windows(roomRef)
        val before = parent.children.toSet()
        val screen = backgroundScope.launch { saved.collect {} }
        runCurrent()
        screen.cancel()
        runCurrent()
        assertEquals(before, parent.children.toSet())

        val reopened = mockk<NativeProductRoom>(relaxed = true)
        coEvery { store.openProductRoom(productId, "conversation", any()) } returns reopened
        backgroundScope.launch { saved.collect {} }
        backgroundScope.launch { rooms.windows(roomRef).collect {} }
        runCurrent()
        coVerify(exactly = 2) { store.openProductRoom(productId, "conversation", any()) }
        assertTrue(rooms.markSeen(roomRef, listOf("new")))
        verify { reopened.markSeen(listOf("new")) }
    }

    @Test
    fun `a cancelled page is not mistaken for a closed room`() = runTest {
        val rooms = ProductKeptRooms(access, backgroundScope)
        backgroundScope.launch { rooms.windows(roomRef).collect {} }
        runCurrent()
        val cancelled = CancellationException("screen stopped")
        coEvery { room.loadOlder() } throws cancelled

        val failure = try {
            rooms.loadOlder(roomRef)
            null
        } catch (error: CancellationException) {
            error
        }

        assertEquals(cancelled, failure)
        assertTrue(rooms.markSeen(roomRef, listOf("still open")))
    }

    @Test
    fun `a refusal reaches the screen with the product's reason, and an unknown outcome shows nothing`() = runTest {
        coEvery { room.edit("m1", "new text") } returns NativeProductRoomActionOutcome.Refused("Too late to edit.")
        coEvery { room.toggleReaction("m1", "👍") } returns NativeProductRoomActionOutcome.Unknown
        val rooms = ProductKeptRooms(access, backgroundScope)
        val refusals = mutableListOf<NativeChatRefusal>()
        backgroundScope.launch { rooms.windows(roomRef).collect {} }
        backgroundScope.launch { rooms.refusals(roomRef).collect { refusals += it } }
        runCurrent()

        assertEquals(NativeProductRoomActionOutcome.Refused("Too late to edit."), rooms.edit(roomRef, "m1", "new text"))
        assertTrue(rooms.toggleReaction(roomRef, "m1", "👍"))
        runCurrent()

        assertEquals(listOf(NativeChatRefusal("m1", NativeChatRefusedAction.EDIT, "Too late to edit.")), refusals)
    }

    @Test
    fun `a refusal that answers after the room closed and opened again shows nothing`() = runTest {
        val answer = CompletableDeferred<NativeProductRoomActionOutcome>()
        coEvery { room.toggleReaction("m1", "👍") } coAnswers { answer.await() }
        val reopened = mockk<NativeProductRoom>(relaxed = true)
        coEvery { reopened.edit("m1", "new text") } returns NativeProductRoomActionOutcome.Refused("Now.")
        val rooms = ProductKeptRooms(access, backgroundScope)
        val refusals = mutableListOf<NativeChatRefusal>()
        backgroundScope.launch { rooms.refusals(roomRef).collect { refusals += it } }
        val screen = backgroundScope.launch { rooms.windows(roomRef).collect {} }
        runCurrent()
        val acting = async { rooms.toggleReaction(roomRef, "m1", "👍") }
        runCurrent()

        // The screen closes while the product decides, and opens the room again.
        screen.cancel()
        runCurrent()
        coEvery { store.openProductRoom(productId, "conversation", any()) } returns reopened
        backgroundScope.launch { rooms.windows(roomRef).collect {} }
        runCurrent()
        answer.complete(NativeProductRoomActionOutcome.Refused("Too late."))
        assertTrue(acting.await())
        assertEquals(NativeProductRoomActionOutcome.Refused("Now."), rooms.edit(roomRef, "m1", "new text"))
        runCurrent()

        assertEquals(listOf(NativeChatRefusal("m1", NativeChatRefusedAction.EDIT, "Now.")), refusals)
    }

    @Test
    fun `only the sending screen receives a missing quote result`() = runTest {
        val rooms = ProductKeptRooms(access, backgroundScope)
        val screen = backgroundScope.launch { rooms.windows(roomRef).collect {} }
        runCurrent()
        coEvery { room.sendText("draft", "quote") } returns NativeProductRoomActionOutcome.QuoteUnavailable
        assertEquals(NativeProductRoomActionOutcome.QuoteUnavailable, rooms.send(roomRef, "draft", "quote"))

        val answer = CompletableDeferred<NativeProductRoomActionOutcome>()
        coEvery { room.sendText("late", "quote") } coAnswers { answer.await() }
        val sending = async { rooms.send(roomRef, "late", "quote") }
        runCurrent()
        screen.cancel()
        runCurrent()
        answer.complete(NativeProductRoomActionOutcome.QuoteUnavailable)
        assertEquals(NativeProductRoomActionOutcome.Unknown, sending.await())
    }

    @Test
    fun `nothing reaches a room no screen shows`() = runTest {
        val rooms = ProductKeptRooms(access, backgroundScope)

        assertNull(rooms.send(roomRef, "hi", replyTo = null))
        assertNull(rooms.edit(roomRef, "m1", "new text"))
        assertFalse(rooms.jumpTo(roomRef, "m1"))
        coVerify(exactly = 0) { store.openProductRoom(any(), any(), any()) }
    }

    private companion object {
        val EMPTY_WINDOW = NativeProductRoomWindow(
            messages = emptyList(),
            older = NativeProductRoomEdge.END,
            newer = NativeProductRoomEdge.END,
            readiness = NativeProductRoomReadiness.READY,
        )
    }
}
