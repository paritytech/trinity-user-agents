@file:OptIn(ExperimentalMaterial3Api::class)

package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.compose

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.avatar.AvatarModelMocks
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaModalBottomSheet
import io.paritytech.polkadotapp.design.components.empty.EmptyScreenState
import io.paritytech.polkadotapp.design.components.progress.LoadingScreenState
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.topbar.PolkadotSearchAppBar
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_impl.R
import io.paritytech.polkadotapp.feature_chats_impl.presentation.chatSearch.compose.components.ChatSearchNoResults
import io.paritytech.polkadotapp.feature_chats_impl.presentation.chatSearch.compose.components.ChatSearchPersonList
import io.paritytech.polkadotapp.feature_chats_impl.presentation.chatSearch.compose.components.ChatSearchPersonRow
import io.paritytech.polkadotapp.feature_chats_impl.presentation.chatSearch.models.NoRowStatus
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.ShareToChatContract
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.compose.components.ShareConfirmationContent
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareRecipientUiModel
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareRecipientsUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareToChatUiState
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun ShareToChatScreen(contract: ShareToChatContract) {
    val state by contract.state.collectAsStateWithLifecycle()

    BackHandler(onBack = contract::onBackClick)

    ShareToChatScreenInternal(
        state = state,
        onQueryChanged = contract::onQueryChanged,
        onBackClick = contract::onBackClick,
        onRecipientClick = contract::onRecipientClick,
    )

    NovaModalBottomSheet(
        isVisible = state.isConfirmationVisible,
        onDismissRequest = contract::onDismissConfirmation,
        shouldDismissOnBackPress = !state.isSending,
        shouldDismissOnClickOutside = !state.isSending,
    ) {
        state.confirmation?.let { confirmation ->
            ShareConfirmationContent(
                state = confirmation,
                isSending = state.isSending,
                onSendClick = contract::onSendClick,
                onCancelClick = contract::onCancelClick,
            )
        }
    }
}

@Composable
private fun ShareToChatScreenInternal(
    state: ShareToChatUiState,
    onQueryChanged: (String) -> Unit,
    onBackClick: () -> Unit,
    onRecipientClick: (ChatId) -> Unit,
) {
    PolkadotSurface {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .imePadding()
        ) {
            PolkadotSearchAppBar(
                value = state.query,
                onValueChange = onQueryChanged,
                onClear = { onQueryChanged("") },
                onBack = onBackClick,
                placeholder = stringResource(RCommon.string.share_to_chat_search_placeholder),
            )

            when (val recipients = state.recipients) {
                ShareRecipientsUiState.Loading -> LoadingScreenState(modifier = Modifier.fillMaxSize())

                ShareRecipientsUiState.NoChats -> ShareToChatNoChats()

                ShareRecipientsUiState.NoResults -> ChatSearchNoResults(query = state.query)

                is ShareRecipientsUiState.Loaded -> RecipientsList(
                    recipients = recipients.rows,
                    onRecipientClick = onRecipientClick,
                )
            }
        }
    }
}

@Composable
private fun RecipientsList(
    recipients: ImmutableList<ShareRecipientUiModel>,
    onRecipientClick: (ChatId) -> Unit,
) {
    ChatSearchPersonList(
        title = stringResource(RCommon.string.share_to_chat_section_header),
        items = recipients,
        key = { it.key },
    ) { recipient ->
        ChatSearchPersonRow(
            title = recipient.title,
            avatarModel = recipient.avatarModel,
            status = NoRowStatus,
            onClick = { onRecipientClick(recipient.chatId) },
        )
    }
}

@Composable
private fun ShareToChatNoChats() {
    Box(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.Center,
    ) {
        EmptyScreenState(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = PolkadotTheme.spacings.mediumIncreased),
            illustration = painterResource(R.drawable.img_chats_empty_state),
            title = stringResource(RCommon.string.share_to_chat_no_chats_title),
            message = stringResource(RCommon.string.share_to_chat_no_chats_message),
        )
    }
}

@Preview(backgroundColor = 0xFF000000, showBackground = true)
@Composable
private fun ShareToChatScreenPreview() {
    PolkadotTheme {
        ShareToChatScreenInternal(
            state = ShareToChatUiState(
                query = "",
                recipients = ShareRecipientsUiState.Loaded(
                    listOf("alice", "bob").map { name ->
                        ShareRecipientUiModel(
                            chatId = ChatId.fromRawValue(name.encodeToByteArray()),
                            key = name,
                            title = name,
                            avatarModel = AvatarModelMocks.fromName(name),
                        )
                    }.toImmutableList()
                ),
                confirmation = null,
                isConfirmationVisible = false,
                isSending = false,
            ),
            onQueryChanged = {},
            onBackClick = {},
            onRecipientClick = {},
        )
    }
}

@Preview(backgroundColor = 0xFF000000, showBackground = true)
@Composable
private fun ShareToChatNoChatsPreview() {
    PolkadotTheme {
        ShareToChatNoChats()
    }
}
