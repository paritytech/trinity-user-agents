package io.paritytech.polkadotapp.feature_chats_api.presentation.transfer

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.presentation.dynamic.PerMessageStateProvider

interface MultimediaMessageController : PerMessageStateProvider<FileTransferUiState> {
    fun redownload(messageId: ChatMessageId)
    fun cancel(messageId: ChatMessageId)
}
