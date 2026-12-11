package io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.models

import android.net.Uri
import io.paritytech.polkadotapp.design.components.avatar.AvatarUiModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.MediaType

data class ChatMediaViewerUiState(
    val messageId: ChatMessageId,
    val media: Uri,
    val mediaType: MediaType,
    val aspectRatio: Float?,
    val senderName: String,
    val senderAvatar: AvatarUiModel?,
    val sentDate: String,
    val sentTime: String,
    val controlsVisible: Boolean
)
