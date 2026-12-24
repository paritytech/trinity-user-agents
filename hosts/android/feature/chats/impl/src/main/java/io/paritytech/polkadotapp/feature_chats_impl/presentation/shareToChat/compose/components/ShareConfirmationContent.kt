package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.compose.components

import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import io.paritytech.polkadotapp.design.components.avatar.AvatarModelMocks
import io.paritytech.polkadotapp.design.components.avatar.PolkadotAvatar
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_impl.presentation.chatSearch.compose.components.ChatSearchPersonAvatarSize
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareConfirmationUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareNoticeUiModel
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareRecipientUiModel
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareSendActionUiModel
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.SharedMediaStatus
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.SharedMediaUiModel
import kotlinx.collections.immutable.persistentListOf
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
internal fun ShareConfirmationContent(
    state: ShareConfirmationUiState,
    isSending: Boolean,
    onSendClick: () -> Unit,
    onCancelClick: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(PolkadotTheme.spacings.large),
    ) {
        ShareRecipientHeader(recipient = state.recipient)

        VerticalSpacer { large }

        LazyRow(horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small)) {
            items(items = state.media, key = { it.key }) { media ->
                SharedMediaThumbnail(media = media)
            }
        }

        state.notices.forEach { notice ->
            VerticalSpacer { small }

            NovaText(
                text = notice.text(),
                style = PolkadotTheme.typography.body.small,
                color = PolkadotTheme.colors.fg.warning,
            )
        }

        VerticalSpacer { extraLargeIncreased }

        Row(horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small)) {
            PolkadotTextButton(
                modifier = Modifier.weight(1f),
                text = stringResource(RCommon.string.common_cancel),
                style = PolkadotButtonStyle.secondary(),
                enabled = !isSending,
                onClick = onCancelClick,
            )

            PolkadotTextButton(
                modifier = Modifier.weight(1f),
                text = stringResource(state.sendAction.labelRes()),
                enabled = state.sendAction.enabled,
                loading = state.sendAction.loading,
                onClick = onSendClick,
            )
        }
    }
}

@Composable
private fun ShareRecipientHeader(recipient: ShareRecipientUiModel) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.extraMedium),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        PolkadotAvatar(
            modifier = Modifier.size(ChatSearchPersonAvatarSize),
            model = recipient.avatarModel,
        )

        Column {
            NovaText(
                text = stringResource(RCommon.string.share_to_chat_confirmation_title),
                style = PolkadotTheme.typography.body.small,
                color = PolkadotTheme.colors.fg.secondary,
            )

            NovaText(
                text = recipient.title,
                style = PolkadotTheme.typography.title.medium,
                color = PolkadotTheme.colors.fg.primary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

private fun ShareSendActionUiModel.labelRes(): Int {
    return if (isRetry) RCommon.string.common_retry else RCommon.string.common_send
}

@Composable
private fun ShareNoticeUiModel.text(): String = when (this) {
    ShareNoticeUiModel.RecipientUnavailable -> stringResource(RCommon.string.share_to_chat_notice_recipient_unavailable)

    is ShareNoticeUiModel.Unsupported -> pluralStringResource(RCommon.plurals.share_to_chat_notice_unsupported, count, count)

    is ShareNoticeUiModel.Unreadable -> pluralStringResource(RCommon.plurals.share_to_chat_notice_unreadable, count, count)

    is ShareNoticeUiModel.TooLarge -> pluralStringResource(RCommon.plurals.share_to_chat_notice_too_large, count, count, maxMegabytes)

    is ShareNoticeUiModel.SendFailed -> pluralStringResource(RCommon.plurals.share_to_chat_notice_send_failed, count, count)
}

@Preview(backgroundColor = 0xFF000000, showBackground = true)
@Composable
private fun ShareConfirmationContentPreview() {
    PolkadotTheme {
        ShareConfirmationContent(
            state = ShareConfirmationUiState(
                recipient = ShareRecipientUiModel(
                    chatId = ChatId.fromRawValue("alice".encodeToByteArray()),
                    key = "recipient",
                    title = "alice",
                    avatarModel = AvatarModelMocks.fromName("alice"),
                ),
                media = persistentListOf(
                    SharedMediaUiModel(key = "0", previewUri = Uri.EMPTY, isVideo = false, status = SharedMediaStatus.SENT),
                    SharedMediaUiModel(key = "1", previewUri = Uri.EMPTY, isVideo = true, status = SharedMediaStatus.FAILED),
                    SharedMediaUiModel(key = "2", previewUri = Uri.EMPTY, isVideo = false, status = SharedMediaStatus.REJECTED),
                ),
                notices = persistentListOf(
                    ShareNoticeUiModel.TooLarge(count = 1, maxMegabytes = 128),
                    ShareNoticeUiModel.SendFailed(count = 1),
                ),
                sendAction = ShareSendActionUiModel(isRetry = true, enabled = true, loading = false),
            ),
            isSending = false,
            onSendClick = {},
            onCancelClick = {},
        )
    }
}
