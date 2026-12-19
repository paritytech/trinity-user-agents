package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.mockk.mockk
import io.paritytech.polkadotapp.feature_chats_api.domain.model.OpenChatRequest
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatMenuAction
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatToolbarAction
import org.junit.Assert.assertEquals
import org.junit.Test

class ChatMenuActionsProviderTest {
    private val provider = ChatMenuActionsProvider()
    private val contactChat = mockk<OpenChatRequest.StartChatWithContact>()
    private val sendMessage = ChatUserInputState.SendMessage(
        paymentState = ChatUserInputState.SendMessage.Payment.NotAvailable,
        attachmentsSupported = true,
    )

    @Test
    fun `a chat you can message offers video then voice call`() {
        val actions = provider.getToolbarActions(contactChat, sendMessage, addMenuIconForcibly = false)

        assertEquals(listOf(ChatToolbarAction.VIDEO_CALL, ChatToolbarAction.AUDIO_CALL, ChatToolbarAction.MENU), actions)
    }

    @Test
    fun `a pending chat offers no calls`() {
        val pending = listOf(
            ChatUserInputState.SendChatRequest,
            ChatUserInputState.WaitChatRequestApproval,
            ChatUserInputState.AcceptChatRequest,
        ).map { provider.getToolbarActions(contactChat, it, addMenuIconForcibly = false) }

        assertEquals(List(3) { listOf(ChatToolbarAction.MENU) }, pending)
    }

    @Test
    fun `the menu is there unless the chat is cancelled`() {
        val cancelled = provider.getToolbarActions(contactChat, ChatUserInputState.ChatRequestCancelled, addMenuIconForcibly = false)
        val removed = provider.getToolbarActions(contactChat, ChatUserInputState.ChatRemoved, addMenuIconForcibly = false)

        assertEquals(listOf(emptyList(), listOf(ChatToolbarAction.MENU)), listOf(cancelled, removed))
    }

    @Test
    fun `an open chat menu offers copy, leave and block while a pending or blocked one offers only copy`() {
        val fullMenu = listOf(ChatMenuAction.COPY_USERNAME, ChatMenuAction.LEAVE_CHAT, ChatMenuAction.BLOCK_USER)
        val copyOnly = listOf(ChatMenuAction.COPY_USERNAME)

        val menus = listOf(
            sendMessage,
            ChatUserInputState.PeerLeft,
            ChatUserInputState.WaitChatRequestApproval,
            ChatUserInputState.UnblockUser,
        ).map(provider::getChatMenuActions)

        assertEquals(listOf(fullMenu, fullMenu, copyOnly, copyOnly), menus)
    }
}
