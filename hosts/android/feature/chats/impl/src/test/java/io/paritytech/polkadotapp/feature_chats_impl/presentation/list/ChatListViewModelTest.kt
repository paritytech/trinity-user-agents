package io.paritytech.polkadotapp.feature_chats_impl.presentation.list

import androidx.lifecycle.viewModelScope
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.feature_calls_api.domain.models.ActiveCallState
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMessageRenderersById
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ActivityPreviewUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.LastMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.domain.interactors.ChatListInteractor
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.Chat
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatAvatar
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatDisplay
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatDraft
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatDraftRelation
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatSummaryBadge
import io.paritytech.polkadotapp.feature_chats_impl.presentation.list.models.ChatListUiState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

class ChatListViewModelTest {
    private val room = ChatId.forExtensionRoom("ProductBot_chess", "lobby")
    private val models = mutableListOf<ChatListViewModel>()
    private val lastMessagePreview = ChatPreview.Message(
        ChatMessage(
            id = "m1",
            chatId = room,
            timestamp = 5L,
            origin = ChatMessageOrigin.Extension("ProductBot_chess"),
            content = ChatMessage.Content.Text("Your move"),
            status = ChatMessage.Status.IS_READ,
            sortOrder = null,
        ),
    )

    @Before
    fun setUp() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun tearDown() {
        models.forEach { it.viewModelScope.cancel() }
        Dispatchers.resetMain()
    }

    // The activity is live, so the row shows it in place of the last message and of a draft of the user.
    @Test
    fun `an activity replaces the preview line, also over a draft`() = runBlocking<Unit> {
        val chat = chat(activity = ChatRoomActivityModel("Ben is typing", ongoing = true), badge = ChatSummaryBadge.None)

        val row = rowOf(chat, drafts = mapOf(room to ChatDraft("Good move", ChatDraftRelation.None)))

        assertEquals(ActivityPreviewUiModel(timestamp = 5L, text = "Ben is typing", ongoing = true), row.preview)
    }

    @Test
    fun `an image badge reaches the row as an image`() = runBlocking<Unit> {
        val row = rowOf(chat(activity = null, badge = ChatSummaryBadge.Image("https://example.invalid/badge.png")), drafts = emptyMap())

        assertEquals(ChatListUiState.Badge.Image("https://example.invalid/badge.png"), row.badge)
    }

    // A product can declare a badge for its room before the room has a message, and the row shows it.
    @Test
    fun `an empty room shows only the badge that its product declares`() = runBlocking<Unit> {
        val badges = listOf(
            ChatSummaryBadge.DeclaredCount(3),
            ChatSummaryBadge.Image("https://example.invalid/badge.png"),
            ChatSummaryBadge.Unread(2),
            ChatSummaryBadge.Notification,
            ChatSummaryBadge.None,
        )

        val rows = badges.map { badge ->
            val row = rowOf(chat(activity = null, badge = badge, preview = ChatPreview.EmptyChat, hasUnseenReaction = true), drafts = emptyMap())
            Triple(row.preview, row.badge, row.hasReaction)
        }

        assertEquals(
            listOf(
                Triple(null, ChatListUiState.Badge.Unread(3), false),
                Triple(null, ChatListUiState.Badge.Image("https://example.invalid/badge.png"), false),
                Triple(null, ChatListUiState.Badge.None, false),
                Triple(null, ChatListUiState.Badge.None, false),
                Triple(null, ChatListUiState.Badge.None, false),
            ),
            rows,
        )
    }

    @Test
    fun `a room with a message shows the host count, the declared count and the heart`() = runBlocking<Unit> {
        val rows = listOf(ChatSummaryBadge.Unread(2), ChatSummaryBadge.DeclaredCount(3)).map { badge ->
            val row = rowOf(chat(activity = null, badge = badge, hasUnseenReaction = true), drafts = emptyMap())
            Triple(row.preview, row.badge, row.hasReaction)
        }

        val preview = LastMessageUiModel.Text(timestamp = 5L, isIncoming = true, message = "Your move")
        assertEquals(
            listOf(Triple(preview, ChatListUiState.Badge.Unread(2), true), Triple(preview, ChatListUiState.Badge.Unread(3), true)),
            rows,
        )
    }

    private suspend fun rowOf(chat: Chat, drafts: Map<ChatId, ChatDraft>): ChatListUiState.ChatItem {
        val model = ChatListViewModel(FakeListInteractor(chat, drafts), mockk(relaxed = true), mockk(relaxed = true))
        models += model
        val state = withTimeout(5_000) { model.state.first { it is LoadingState.Loaded } } as LoadingState.Loaded
        return state.data.chats.single()
    }

    private fun chat(
        activity: ChatRoomActivityModel?,
        badge: ChatSummaryBadge,
        preview: ChatPreview = lastMessagePreview,
        hasUnseenReaction: Boolean = false,
    ) = Chat(
        id = room,
        display = ChatDisplay("Chess Club", ChatAvatar.Account("Chess Club", themeSeed = byteArrayOf(1))),
        preview = preview,
        timestamp = 5L,
        unreadBadge = badge,
        hasUnseenReaction = hasUnseenReaction,
        activity = activity,
        customPreviewRenderer = null,
    )

    // ChatListInteractor.subscribeChats takes a context parameter, which mockk cannot stub.
    private class FakeListInteractor(private val chat: Chat, private val drafts: Map<ChatId, ChatDraft>) : ChatListInteractor {
        context(scope: ComputationalScope)
        override fun subscribeChats(): Flow<List<Chat>> = flowOf(listOf(chat))

        context(scope: ComputationalScope)
        override fun subscribeCallSignaling(): Flow<List<ChatMessage>> = flowOf(emptyList())

        override fun subscribeActiveCall(): Flow<ActiveCallState?> = flowOf(null)

        override fun subscribeAllCustomMessageRenderers(): Flow<CustomChatMessageRenderersById> = flowOf(emptyMap())

        override fun subscribePendingIncomingRequestsCount(): Flow<Int> = flowOf(0)

        override suspend fun handleChatOpen(chatId: ChatId): Boolean = false

        override fun subscribeDrafts(): Flow<Map<ChatId, ChatDraft>> = flowOf(drafts)
    }
}
