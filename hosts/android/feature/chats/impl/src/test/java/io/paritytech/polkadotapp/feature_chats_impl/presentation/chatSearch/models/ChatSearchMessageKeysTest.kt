package io.paritytech.polkadotapp.feature_chats_impl.presentation.chatSearch.models

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.search.ChatListSearchResult
import org.junit.Assert.assertEquals
import org.junit.Test

class ChatSearchMessageKeysTest {
    @Test
    fun `the same product message id in two rooms yields distinct rows and opens the right room`() {
        val rooms = listOf("first", "second").map { ChatId.forExtensionRoom("ProductBot_example.dot", it) }
        val hits = rooms.map { ChatListSearchResult.Message("m1", "Room", it, "m1", "hello", 1) }
        val rows = hits.toSearchSections("hello", emptyMap()).single().rows
        assertEquals(2, rows.map { it.key }.distinct().size)
        assertEquals(rooms.map { ChatSearchRowAction.OpenMessage(it, "m1") }, rows.map { it.action })
    }
}
