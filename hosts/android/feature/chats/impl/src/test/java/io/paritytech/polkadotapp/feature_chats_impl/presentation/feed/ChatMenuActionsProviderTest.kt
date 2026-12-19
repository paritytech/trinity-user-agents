package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.AllowedMessageMenuAction
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import kotlinx.collections.immutable.persistentListOf
import org.junit.Assert.assertEquals
import org.junit.Test

/** The user deletes only the messages they wrote, and only in a room whose product keeps its messages. */
class ChatMenuActionsProviderTest {
    private val provider = ChatMenuActionsProvider()
    private val canSend = ChatUserInputState.SendMessage(
        paymentState = ChatUserInputState.SendMessage.Payment.NotAvailable,
        attachmentsSupported = false,
    )

    @Test
    fun `delete is offered for the user's own message in a room the product keeps`() {
        val offered = listOf(
            deletes(message(ChatMessageUiModel.Direction.OUTGOING), canSend, keptByProduct = true),
            deletes(message(ChatMessageUiModel.Direction.INCOMING), canSend, keptByProduct = true),
            deletes(message(ChatMessageUiModel.Direction.OUTGOING), canSend, keptByProduct = false),
            deletes(message(ChatMessageUiModel.Direction.OUTGOING), ChatUserInputState.Nothing, keptByProduct = true),
        )

        assertEquals(listOf(true, false, false, false), offered)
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
