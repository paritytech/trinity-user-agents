package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.FirstNewMessageInfo
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ReplyPreview
import io.paritytech.polkadotapp.feature_chats_impl.domain.interactors.ChatFeedInteractor
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatMessagesState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatPageEdgeUiState
import kotlinx.collections.immutable.persistentListOf
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A tap on a quote brings its message into the feed of a room that pages, or tells the user it is gone. */
class ChatFeedPagingTest {
    private val chatId = ChatId.forExtensionRoom("ProductBot_kept.dot", "conversation")
    private val interactor = mockk<ChatFeedInteractor>()

    @Test
    fun `the first ready page sets the unread anchor rather than a cached page or later update`() = runTest {
        val cached = text("cached").copy(status = ChatMessageUiModel.Status.DELIVERED)
        val first = text("first").copy(status = ChatMessageUiModel.Status.DELIVERED)
        val pages = flowOf(
            emptyList<ChatMessageUiModel>() to false,
            listOf(cached) to false,
            listOf(cached, first) to true,
            listOf(cached) to true,
        )

        assertEquals(listOf(null, FirstNewMessageInfo(index = 1, messageId = "first")), pages.initialUnreadMessage().toList())
    }

    @Test
    fun `a quoted message outside the window is paged in, then shown`() = runTest {
        val shown = MutableStateFlow(feed(reply("u2", quoting = "c0", ReplyPreview.Content.Text("the first message"))))
        coEvery { interactor.jumpToMessage(chatId, "c0") } coAnswers {
            shown.value = feed(text("c0"), reply("u2", quoting = "c0", ReplyPreview.Content.Text("the first message")))
            true
        }

        assertTrue(ChatFeedPaging(chatId, interactor, shown).load("c0"))
    }

    @Test
    fun `a quote of a message the product no longer has asks no page`() = runTest {
        val shown = MutableStateFlow(feed(reply("c3", quoting = "c9", ReplyPreview.Content.Unavailable)))

        assertFalse(ChatFeedPaging(chatId, interactor, shown).load("c9"))
        coVerify(exactly = 0) { interactor.jumpToMessage(any(), any()) }
    }

    @Test
    fun `a jump that finds no message loads nothing`() = runTest {
        val shown = MutableStateFlow(feed(reply("u2", quoting = "c0", ReplyPreview.Content.Text("the first message"))))
        coEvery { interactor.jumpToMessage(chatId, "c0") } returns false

        assertFalse(ChatFeedPaging(chatId, interactor, shown).load("c0"))
    }

    private fun feed(vararg messages: ChatMessageUiModel): LoadingState<ChatMessagesState> = LoadingState.Loaded(
        ChatMessagesState(
            messages = persistentListOf(*messages),
            olderPage = ChatPageEdgeUiState.MORE,
            newerPage = ChatPageEdgeUiState.END,
        ),
    )

    private fun text(id: String) = ChatMessageUiModel.Text(
        id = id,
        timestamp = 1L,
        direction = ChatMessageUiModel.Direction.INCOMING,
        status = ChatMessageUiModel.Status.SEEN,
        origin = ChatMessageOrigin.User,
        text = id,
        replyPreview = null,
        reactions = persistentListOf(),
        isEdited = false,
    )

    private fun reply(id: String, quoting: String, quote: ReplyPreview.Content) =
        text(id).copy(replyPreview = ReplyPreview(messageId = quoting, title = "", content = quote))
}
