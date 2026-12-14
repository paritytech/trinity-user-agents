package io.paritytech.polkadotapp.feature_chats_impl.domain.roomPolicy

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ChatListBadge
import uniffi.truapi.ChatListLine
import uniffi.truapi.ChatListRow
import uniffi.truapi.ChatRoomActivity
import uniffi.truapi.ChatRoomBadge
import uniffi.truapi.ChatRoomPreview

class ChatRoomPolicyTest {
    @Test
    fun `a room without declarations gets every host default`() {
        assertEquals(ChatRoomPolicy.Defaults, ChatRoomPolicy.from(null))
    }

    @Test
    fun `the policy carries the configuration generation, so a screen asks its questions again`() {
        assertEquals(7L, ChatRoomPolicy.from(declarations().copy(configGeneration = 7)).configGeneration)
    }

    @Test
    fun `LIST-BADGE-001 a room without a preview keeps the host count and line`() {
        assertEquals(
            ChatListRow(
                pinned = false,
                productTime = null,
                badge = ChatListBadge.Count(4u),
                declaredUnread = null,
                line = ChatListLine.HostLastMessage,
                unseenReaction = true,
            ),
            ChatRoomPolicy.from(declarations()).listRow(hostUnreadCount = 4, hostUnseenReaction = true),
        )
    }

    // The declared timestamp orders the row, also when the host holds a newer message.
    @Test
    fun `the stored preview gives the row through the core's rules`() {
        val activity = ChatRoomActivity("Ben is typing", ongoing = true)
        val preview = ChatRoomPreview(
            timestamp = 5_000uL,
            badge = ChatRoomBadge.UnreadCount(3u),
            lastMessage = null,
            lastReaction = null,
            unseenReactions = 2u,
            pinned = true,
            activity = activity,
        )

        val row = ChatRoomPolicy.from(declarations(preview = preview)).listRow(hostUnreadCount = 9, hostUnseenReaction = false)

        assertEquals(
            ChatListRow(
                pinned = true,
                productTime = 5_000uL,
                badge = ChatListBadge.Count(3u),
                declaredUnread = 3u,
                line = ChatListLine.Activity(activity),
                unseenReaction = true,
            ),
            row,
        )
    }

    @Test
    fun `the metadata gives the empty-room text and the description`() {
        val policy = ChatRoomPolicy.from(declarations(description = "Weather for your city", placeholder = "No games yet"))

        assertEquals("Weather for your city" to "No games yet", policy.description to policy.placeholder)
    }
}
