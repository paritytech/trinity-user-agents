package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import org.junit.Assert.assertEquals
import org.junit.Test

class ChatSummaryOrderTest {
    private val now = 1_000_000L

    @Test
    fun `chat with the later stored message comes first even when the sender clock ran ahead`() {
        val alice = chatWithMessage(seed = 1, sortOrder = 1, timestamp = now + 60_000)
        val bob = chatWithMessage(seed = 2, sortOrder = 2, timestamp = now)

        assertEquals(listOf(bob, alice), chatListOrder(listOf(alice, bob)))
    }

    @Test
    fun `pinned chat stays on top`() {
        val pinned = chatWithMessage(seed = 1, sortOrder = 1, timestamp = now, order = Order.PinToTop)
        val latest = chatWithMessage(seed = 2, sortOrder = 5, timestamp = now + 1_000)

        assertEquals(listOf(pinned, latest), chatListOrder(listOf(latest, pinned)))
    }

    @Test
    fun `pinned chat without a visible message stays on top`() {
        val pinnedEmpty = emptyChat(seed = 1, createdAt = now, order = Order.PinToTop)
        val latest = chatWithMessage(seed = 2, sortOrder = 5, timestamp = now + 1_000)

        assertEquals(listOf(pinnedEmpty, latest), chatListOrder(listOf(latest, pinnedEmpty)))
    }

    @Test
    fun `chat without messages goes below chats with messages`() {
        val empty = emptyChat(seed = 1, createdAt = now + 60_000)
        val withMessage = chatWithMessage(seed = 2, sortOrder = 0, timestamp = now)

        assertEquals(listOf(withMessage, empty), chatListOrder(listOf(empty, withMessage)))
    }

    @Test
    fun `chats from before ordering sort by timestamp below ordered ones`() {
        val legacyOld = chatWithMessage(seed = 1, sortOrder = 0, timestamp = now)
        val legacyNew = chatWithMessage(seed = 2, sortOrder = 0, timestamp = now + 1_000)
        val ordered = chatWithMessage(seed = 3, sortOrder = 1, timestamp = now - 1_000)

        assertEquals(
            listOf(ordered, legacyNew, legacyOld),
            chatListOrder(listOf(legacyOld, legacyNew, ordered))
        )
    }

    @Test
    fun `a product room and a native DM order by comparable time, not their separate sequence counters`() {
        val dm = chatWithMessage(seed = 1, sortOrder = 1, timestamp = now)
        val product = productRoom(seed = 2, timestamp = now + 1_000)

        assertEquals(listOf(product, dm), chatListOrder(listOf(dm, product)))

        val newerDm = chatWithMessage(seed = 1, sortOrder = 1, timestamp = now + 2_000)
        assertEquals(listOf(newerDm, product), chatListOrder(listOf(product, newerDm)))
    }

    @Test
    fun `a skewed triple has one order for every permutation`() {
        val a = chatWithMessage(seed = 1, sortOrder = 10, timestamp = 100)
        val b = chatWithMessage(seed = 2, sortOrder = 5, timestamp = 300)
        val c = productRoom(seed = 3, timestamp = 200)
        val expected = listOf(c, a, b)

        for (order in listOf(
            listOf(a, b, c),
            listOf(a, c, b),
            listOf(b, a, c),
            listOf(b, c, a),
            listOf(c, a, b),
            listOf(c, b, a),
        )) {
            assertEquals(expected, chatListOrder(order))
        }
    }

    @Test
    fun `equal product rooms tie-break on the chat id for every permutation`() {
        val first = productRoom(seed = 1, timestamp = now)
        val second = productRoom(seed = 2, timestamp = now)
        val dm = chatWithMessage(seed = 9, sortOrder = 1, timestamp = now)

        val expected = listOf(first, second, dm)
        assertEquals(expected, chatListOrder(listOf(second, dm, first)))
        assertEquals(expected, chatListOrder(listOf(first, second, dm)))
    }

    private fun productRoom(seed: Byte, timestamp: Long): ChatSummary {
        val chatId = ChatId.forExtensionRoom("ProductBot_product.dot", "room$seed")
        val message = ChatMessage(
            id = "product-$seed",
            chatId = chatId,
            timestamp = timestamp,
            origin = ChatMessageOrigin.Extension("ProductBot_product.dot"),
            content = ChatMessage.Content.Text("hi"),
            status = ChatMessage.Status.IS_SENT,
            sortOrder = null,
        )
        return summary(
            chatId,
            ChatPreview.Message(message),
            Order.ByTimestamp,
            timestamp,
            lastMessageSortOrder = null,
            productTime = timestamp,
            fromProductStore = true,
        )
    }

    private fun chatWithMessage(seed: Byte, sortOrder: Long, timestamp: Long, order: Order = Order.ByTimestamp): ChatSummary {
        val chatId = chatId(seed)
        val message = ChatMessage(
            id = "message-$seed",
            chatId = chatId,
            timestamp = timestamp,
            origin = ChatMessageOrigin.User,
            content = ChatMessage.Content.Text("hi"),
            status = ChatMessage.Status.IS_SENT,
            sortOrder = null,
        )
        return summary(chatId, ChatPreview.Message(message, order), order, timestamp, sortOrder)
    }

    private fun emptyChat(seed: Byte, createdAt: Long, order: Order = Order.ByTimestamp): ChatSummary {
        return summary(chatId(seed), ChatPreview.EmptyChat, order, createdAt, lastMessageSortOrder = null)
    }

    private fun summary(
        chatId: ChatId,
        preview: ChatPreview,
        order: Order,
        timestamp: Long,
        lastMessageSortOrder: Long?,
        productTime: Long? = null,
        fromProductStore: Boolean = false,
    ) = ChatSummary(
        chatId = chatId,
        preview = preview,
        order = order,
        badge = ChatSummaryBadge.None,
        timestamp = timestamp,
        lastMessageSortOrder = lastMessageSortOrder,
        roomMetadata = RoomMetadata(name = null, icon = null),
        hasUnseenReaction = false,
        productTime = productTime,
        fromProductStore = fromProductStore,
        customPreviewRenderer = null,
    )

    private fun chatId(seed: Byte) = ChatId.fromContact(ByteArray(32) { seed }.toDataByteArray())
}
