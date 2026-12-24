package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models

import android.net.Uri
import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.design.components.avatar.AvatarUiModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import kotlinx.collections.immutable.ImmutableList

@Immutable
data class ShareToChatUiState(
    val query: String,
    val recipients: ShareRecipientsUiState,
    val confirmation: ShareConfirmationUiState?,
    val isConfirmationVisible: Boolean,
    val isSending: Boolean,
)

@Immutable
sealed interface ShareRecipientsUiState {
    data object Loading : ShareRecipientsUiState

    data object NoChats : ShareRecipientsUiState

    data object NoResults : ShareRecipientsUiState

    data class Loaded(val rows: ImmutableList<ShareRecipientUiModel>) : ShareRecipientsUiState
}

@Immutable
data class ShareRecipientUiModel(
    val chatId: ChatId,
    val key: String,
    val title: String,
    val avatarModel: AvatarUiModel,
)

@Immutable
data class ShareConfirmationUiState(
    val recipient: ShareRecipientUiModel,
    val media: ImmutableList<SharedMediaUiModel>,
    val notices: ImmutableList<ShareNoticeUiModel>,
    val sendAction: ShareSendActionUiModel,
)

@Immutable
data class SharedMediaUiModel(
    val key: String,
    val previewUri: Uri?,
    val isVideo: Boolean,
    val status: SharedMediaStatus,
)

enum class SharedMediaStatus {
    PREPARING,
    READY,
    SENDING,
    SENT,
    FAILED,
    REJECTED,
}

@Immutable
sealed interface ShareNoticeUiModel {
    data object RecipientUnavailable : ShareNoticeUiModel

    data class Unsupported(val count: Int) : ShareNoticeUiModel

    data class Unreadable(val count: Int) : ShareNoticeUiModel

    data class TooLarge(val count: Int, val maxMegabytes: Long) : ShareNoticeUiModel

    data class SendFailed(val count: Int) : ShareNoticeUiModel
}

@Immutable
data class ShareSendActionUiModel(
    val isRetry: Boolean,
    val enabled: Boolean,
    val loading: Boolean,
)

enum class ShareSendOutcome {
    SENDING,
    SENT,
    FAILED,
}
