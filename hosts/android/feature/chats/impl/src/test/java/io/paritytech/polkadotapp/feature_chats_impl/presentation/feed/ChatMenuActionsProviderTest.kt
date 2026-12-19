package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.AllowedMessageMenuAction
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatFailedSend
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatMenuActionsProviderTest {
    private val provider = ChatMenuActionsProvider()
    private val input = ChatUserInputState.SendMessage(ChatUserInputState.SendMessage.Payment.NotAvailable, true)
    private val message = mockk<ChatMessageUiModel.Text> {
        every { direction } returns ChatMessageUiModel.Direction.OUTGOING
        every { text } returns "hello"
        every { isEdited } returns true
    }

    @Test
    fun `a failure never offers a reply edit or reaction that needs the original message`() {
        val copy = AllowedMessageMenuAction.Copy("hello")
        val discard = AllowedMessageMenuAction.DiscardFailedSend
        val gaveUp = ChatFailedSend(canRetry = true, canSendAgain = false)
        val stale = ChatFailedSend(canRetry = false, canSendAgain = true)
        val refused = ChatFailedSend(canRetry = false, canSendAgain = false)

        assertEquals(
            listOf(
                listOf(copy, AllowedMessageMenuAction.RetryFailedSend, discard),
                listOf(copy, AllowedMessageMenuAction.SendFailedTextAgain, discard),
                listOf(copy, discard),
            ),
            listOf(gaveUp, stale, refused).map { provider.getMessageActions(message, input, it) },
        )
        assertTrue(provider.canLeaveMenuReactions(input))
        assertFalse(provider.canLeaveMenuReactions(input, gaveUp))
    }
}
