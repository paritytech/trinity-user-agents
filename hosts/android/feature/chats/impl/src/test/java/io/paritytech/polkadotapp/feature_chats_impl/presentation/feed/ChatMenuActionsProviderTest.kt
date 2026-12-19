package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.AllowedMessageMenuAction
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatFailedSend
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import kotlinx.collections.immutable.persistentListOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatMenuActionsProviderTest {
    private val provider = ChatMenuActionsProvider()
    private val input = ChatUserInputState.SendMessage(ChatUserInputState.SendMessage.Payment.NotAvailable, true)

    @Test
    fun `a failure never offers a reply edit or reaction that needs the original message`() {
        val message = message(ChatMessageUiModel.Direction.OUTGOING).copy(status = ChatMessageUiModel.Status.FAILED, isEdited = true)
        val copy = AllowedMessageMenuAction.Copy("hi")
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

    @Test
    fun `delete is offered for the user's own message in a room the product keeps`() {
        val pending = message(ChatMessageUiModel.Direction.OUTGOING).copy(status = ChatMessageUiModel.Status.PENDING)
        val offered = listOf(
            deletes(message(ChatMessageUiModel.Direction.OUTGOING), input, keptByProduct = true),
            deletes(pending, input, keptByProduct = true),
            deletes(message(ChatMessageUiModel.Direction.INCOMING), input, keptByProduct = true),
            deletes(message(ChatMessageUiModel.Direction.OUTGOING), input, keptByProduct = false),
            deletes(message(ChatMessageUiModel.Direction.OUTGOING), ChatUserInputState.Nothing, keptByProduct = true),
        )

        assertEquals(listOf(true, false, false, false, false), offered)
    }

    private fun deletes(message: ChatMessageUiModel, input: ChatUserInputState, keptByProduct: Boolean) =
        AllowedMessageMenuAction.Delete in provider.getMessageActions(message, input, deletesUserMessages = keptByProduct)

    private fun message(direction: ChatMessageUiModel.Direction) = ChatMessageUiModel.Text(
        id = "m1",
        timestamp = 1L,
        direction = direction,
        status = ChatMessageUiModel.Status.SENT,
        origin = ChatMessageOrigin.User,
        text = "hi",
        replyPreview = null,
        reactions = persistentListOf(),
        isEdited = false,
    )
}
