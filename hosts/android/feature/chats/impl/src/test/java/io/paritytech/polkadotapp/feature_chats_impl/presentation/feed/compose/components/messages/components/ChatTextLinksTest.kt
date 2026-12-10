package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.compose.components.messages.components

import org.junit.Assert.assertEquals
import org.junit.Test

class ChatTextLinksTest {
    private val webUrlRegex = Regex("[a-z]+\\.(com|org)")

    @Test
    fun `an email address is one email link over the whole address`() {
        val text = "Write to alice@example.com please"

        assertEquals(
            listOf(ChatTextLink(start = 9, end = 26, value = "alice@example.com", isEmail = true)),
            findChatTextLinks(text, webUrlRegex)
        )
    }

    @Test
    fun `a web address and an email address get their own links`() {
        val text = "see example.com and bob@mail.org"

        assertEquals(
            listOf(
                ChatTextLink(start = 4, end = 15, value = "example.com", isEmail = false),
                ChatTextLink(start = 20, end = 32, value = "bob@mail.org", isEmail = true)
            ),
            findChatTextLinks(text, webUrlRegex)
        )
    }

    @Test
    fun `text with no link gives no links`() {
        assertEquals(emptyList<ChatTextLink>(), findChatTextLinks("hello there", webUrlRegex))
    }
}
