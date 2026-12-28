package io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.bot

import androidx.compose.runtime.mutableStateOf
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatLoadingMessages
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatLoadingMessagesTest {
    private val visible = mutableStateOf<List<Any>>(listOf("m1", "m2", "m3"))
    private val loadingMessages = ChatLoadingMessages().apply { visibleItemKeys = { visible.value } }

    private fun spinners() = listOf("m1", "m2", "m3", "m4").filter(loadingMessages::showsSpinner)

    @Test
    fun `a screen of loading messages leaves the spinner to the feed`() {
        listOf("m1", "m2", "m3").forEach(loadingMessages::add)

        assertTrue(loadingMessages.fillScreen)
        assertEquals(emptyList<String>(), spinners())
    }

    @Test
    fun `once one message has drawn, a single one of the rest shows a spinner`() {
        listOf("m1", "m2", "m3").forEach(loadingMessages::add)

        loadingMessages.remove("m1")

        assertFalse(loadingMessages.fillScreen)
        assertEquals(listOf("m2"), spinners())
    }

    @Test
    fun `the spinner goes to a visible message, not to one composed outside the screen`() {
        listOf("m4", "m3").forEach(loadingMessages::add)

        assertEquals(listOf("m3"), spinners())
    }

    @Test
    fun `the spinner moves on when its message leaves the screen`() {
        listOf("m1", "m3").forEach(loadingMessages::add)
        assertEquals(listOf("m1"), spinners())

        visible.value = listOf("m2", "m3")

        assertEquals(listOf("m3"), spinners())
    }

    @Test
    fun `the rest of the chat may show a spinner only once no visible message is loading`() {
        listOf("m1", "m4").forEach(loadingMessages::add)
        assertTrue(loadingMessages.anyVisible)

        loadingMessages.remove("m1")

        assertFalse(loadingMessages.anyVisible)
    }

    @Test
    fun `the visible messages are not read while nothing is loading`() {
        var reads = 0
        loadingMessages.visibleItemKeys = {
            reads++
            visible.value
        }

        assertFalse(loadingMessages.anyVisible)
        assertFalse(loadingMessages.fillScreen)
        assertEquals(emptyList<String>(), spinners())
        assertEquals(0, reads)
    }

    @Test
    fun `an empty chat shows no spinner`() {
        visible.value = emptyList()

        assertFalse(loadingMessages.fillScreen)
        assertEquals(emptyList<String>(), spinners())
    }
}
