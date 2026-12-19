package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.common.presentation.ui.errors.PresentationThrowable
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.OpenChatRequest
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ReplyPreview
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageNotSentError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageOutcomeUnknownError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageRefusedError
import io.paritytech.polkadotapp.feature_chats_impl.domain.interactors.ChatFeedInteractor
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.MessageNotSentPresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.MessageUnconfirmedPresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatSendMessageInputState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.InputMessageRelation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ChatStoreException
import kotlin.reflect.KClass

private val NOT_SENT = listOf(MessageNotSentPresentationError::class)

/**
 * The composer clears the input before the store answers. When the store refuses the write before keeping
 * anything, the user must get the text back with what it was for, without losing what they typed since.
 */
class ChatFeedComposerTest {
    private val room = ChatId.forExtensionRoom("extension", "room")
    private val interactor = mockk<ChatFeedInteractor>()
    private val input = MutableStateFlow(ChatSendMessageInputState())
    private val errors = mutableListOf<PresentationThrowable>()
    private val composer = ChatFeedComposer(OpenChatRequest.ExistingChat(room), interactor, input) { errors += it }
    private val sendMessage = ChatUserInputState.SendMessage(ChatUserInputState.SendMessage.Payment.NotAvailable, true)
    private val reply = InputMessageRelation.Reply(ReplyPreview("product-1", "Product", ReplyPreview.Content.Text("question")))
    private val edit = InputMessageRelation.Edit("user-1", originalText = "first")
    private val refused = MessageNotSentError(RuntimeException("route expired"))

    @Test
    fun `a sent message leaves the input empty`() = runBlocking<Unit> {
        coEvery { interactor.sendTextMessage(room, "hello", null) } returns Unit

        send("hello", InputMessageRelation.None)

        assertEquals(Outcome(ChatSendMessageInputState(), errors = emptyList()), outcome())
    }

    @Test
    fun `a refused message comes back as it was`() = runBlocking<Unit> {
        coEvery { interactor.sendTextMessage(room, "hello", null) } throws refused

        send("hello", InputMessageRelation.None)

        assertEquals(Outcome(ChatSendMessageInputState("hello"), errors = NOT_SENT), outcome())
    }

    // Without the edit relation the restored text would go out as a new message on the next tap.
    @Test
    fun `a refused edit comes back as an edit`() = runBlocking<Unit> {
        coEvery { interactor.sendEdit(room, "user-1", "second") } throws refused

        send("second", edit)

        assertEquals(Outcome(ChatSendMessageInputState("second", edit), errors = NOT_SENT), outcome())
    }

    @Test
    fun `a refused reply comes back as a reply`() = runBlocking<Unit> {
        coEvery { interactor.sendTextMessage(room, "answer", "product-1") } throws refused

        send("answer", reply)

        assertEquals(Outcome(ChatSendMessageInputState("answer", reply), errors = NOT_SENT), outcome())
    }

    @Test
    fun `a refused message goes before text typed since`() = runBlocking<Unit> {
        coEvery { interactor.sendTextMessage(room, "hello", null) } answers {
            composer.updateInput("later")
            throw refused
        }

        send("hello", InputMessageRelation.None)

        assertEquals(Outcome(ChatSendMessageInputState("hello\nlater"), errors = NOT_SENT), outcome())
    }

    // Merging an edit into newer text would send it as a new message, so the newer text wins and the error tells the user.
    @Test
    fun `a refused edit never replaces text typed since`() = runBlocking<Unit> {
        coEvery { interactor.sendEdit(room, "user-1", "second") } answers {
            composer.updateInput("later")
            throw refused
        }

        send("second", edit)

        assertEquals(Outcome(ChatSendMessageInputState("later"), errors = NOT_SENT), outcome())
    }

    // Prepending the refused message to an edit or reply of another message would send it as part of that one.
    @Test
    fun `a refused message never joins a reply or edit started since`() = runBlocking<Unit> {
        val otherEdit = ChatSendMessageInputState("first", edit)
        coEvery { interactor.sendTextMessage(room, "hello", null) } answers {
            input.value = otherEdit
            throw refused
        }

        send("hello", InputMessageRelation.None)

        assertEquals(Outcome(otherEdit, errors = NOT_SENT), outcome())
    }

    // A database failure can follow a commit, so the text must not come back to be sent twice.
    @Test
    fun `a store failure that may follow a commit is shown and the text stays out`() = runBlocking<Unit> {
        coEvery { interactor.sendTextMessage(room, "hello", null) } throws ChatStoreException.Database("disk I/O error")

        send("hello", InputMessageRelation.None)

        assertEquals(Outcome(ChatSendMessageInputState(), errors = listOf(UnexpectedPresentationError::class)), outcome())
    }

    // The product took nothing, and its refusal notice already showed: the text comes back with its reply, once.
    @Test
    fun `a reply the product refused comes back as a reply without a second notice`() = runBlocking<Unit> {
        coEvery { interactor.sendTextMessage(room, "answer", "product-1") } throws MessageRefusedError()

        send("answer", reply)

        assertEquals(Outcome(ChatSendMessageInputState("answer", reply), errors = emptyList()), outcome())
    }

    @Test
    fun `an edit the product refused comes back as an edit without a second notice`() = runBlocking<Unit> {
        coEvery { interactor.sendEdit(room, "user-1", "second") } throws MessageRefusedError()

        send("second", edit)

        assertEquals(Outcome(ChatSendMessageInputState("second", edit), errors = emptyList()), outcome())
    }

    // The product may have taken it, so neither success nor "not sent" is true, and the text must not invite a resend.
    @Test
    fun `a message whose outcome is unknown says so and the text stays out`() = runBlocking<Unit> {
        coEvery { interactor.sendTextMessage(room, "hello", null) } throws MessageOutcomeUnknownError()

        send("hello", InputMessageRelation.None)

        assertEquals(Outcome(ChatSendMessageInputState(), errors = listOf(MessageUnconfirmedPresentationError::class)), outcome())
    }

    private suspend fun send(text: String, relation: InputMessageRelation) {
        input.value = ChatSendMessageInputState(text, relation)
        composer.send(sendMessage, text, relation)
    }

    private fun outcome() = Outcome(input.value, errors.map { it::class })

    private data class Outcome(val input: ChatSendMessageInputState, val errors: List<KClass<*>>)
}
