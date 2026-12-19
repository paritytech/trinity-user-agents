package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.loading.dataOrNull
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_impl.domain.interactors.ChatFeedInteractor
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatMessagesState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatPageEdgeUiState
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/** How long a jump waits for the feed to show the message the core paged to. */
private const val JUMP_SHOW_TIMEOUT_MS = 5_000L

/** The paging and the jumps of the room screen. A room that holds all its messages is complete, so it asks nothing. */
internal class ChatFeedPaging(
    private val chatId: ChatId,
    private val interactor: ChatFeedInteractor,
    private val messagesState: StateFlow<LoadingState<ChatMessagesState>>,
) {
    private val current: ChatMessagesState?
        get() = messagesState.value.dataOrNull

    suspend fun loadOlder() {
        if (current?.olderPage == ChatPageEdgeUiState.MORE) interactor.loadOlderMessages(chatId)
    }

    suspend fun loadNewer() {
        if (current?.newerPage == ChatPageEdgeUiState.MORE) interactor.loadNewerMessages(chatId)
    }

    suspend fun showNewest() {
        if (current?.newerPage != ChatPageEdgeUiState.END) interactor.showNewestMessages(chatId)
    }

    /**
     * Loads the message into the feed: a room whose product keeps its messages pages until its window holds it, then
     * waits until the feed shows it. False when the room does not page and the feed does not show it, or the room has
     * no such message.
     */
    suspend fun load(messageId: ChatMessageId): Boolean {
        if (isLoaded(current, messageId)) return true
        if (!interactor.jumpToMessage(chatId, messageId)) return false
        return withTimeoutOrNull(JUMP_SHOW_TIMEOUT_MS) { messagesState.first { isLoaded(it.dataOrNull, messageId) } } != null
    }

    private fun isLoaded(state: ChatMessagesState?, messageId: ChatMessageId) = state?.messages.orEmpty().any { it.id == messageId }
}
