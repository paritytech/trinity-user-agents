package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.FirstNewMessageInfo
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatPagingState
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.persistentListOf

@Immutable
data class ChatMessagesState(
    val messages: ImmutableList<ChatMessageUiModel> = persistentListOf(),
    val firstNewMessageInfo: FirstNewMessageInfo? = null,
    val unreadCounter: Int = 0,
    /** What the feed can load above the oldest message. */
    val olderPage: ChatPageEdgeUiState = ChatPageEdgeUiState.END,
    /** What the feed can load below the newest message. */
    val newerPage: ChatPageEdgeUiState = ChatPageEdgeUiState.END,
)

/** One end of the loaded messages of a room. A room that holds all its messages is complete, so both ends are [END]. */
enum class ChatPageEdgeUiState {
    /** More messages exist past this end. The feed loads them when the user comes near. */
    MORE,
    LOADING,
    END,
}

/** A page that failed is asked again when the user comes near its end. */
fun ChatPagingState.Edge.toUi(): ChatPageEdgeUiState = when (this) {
    ChatPagingState.Edge.MORE,
    ChatPagingState.Edge.FAILED,
    -> ChatPageEdgeUiState.MORE
    ChatPagingState.Edge.LOADING -> ChatPageEdgeUiState.LOADING
    ChatPagingState.Edge.END -> ChatPageEdgeUiState.END
}
