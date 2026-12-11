package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareToChatUiState
import kotlinx.coroutines.flow.StateFlow

interface ShareToChatContract {
    val state: StateFlow<ShareToChatUiState>

    fun onQueryChanged(value: String)

    fun onRecipientClick(chatId: ChatId)

    fun onDismissConfirmation()

    fun onSendClick()

    fun onCancelClick()

    fun onBackClick()
}
