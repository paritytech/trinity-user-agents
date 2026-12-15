package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models

import android.net.Uri
import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.Chat
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.SharedMedia
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.isVideo
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.toUi
import kotlinx.collections.immutable.toImmutableList

internal fun List<Chat>?.toRecipientsUiState(query: String): ShareRecipientsUiState {
    val chats = this ?: return ShareRecipientsUiState.Loading
    if (chats.isEmpty()) return ShareRecipientsUiState.NoChats

    val matching = chats.filter { it.display.name.contains(query.trim(), ignoreCase = true) }
    if (matching.isEmpty()) return ShareRecipientsUiState.NoResults

    return ShareRecipientsUiState.Loaded(matching.map { it.toRecipientUi() }.toImmutableList())
}

internal fun Chat.toRecipientUi(): ShareRecipientUiModel {
    return ShareRecipientUiModel(
        chatId = id,
        key = id.value.value.toHexString(),
        title = display.name,
        avatarModel = display.avatar.toUi(forceFresh = false),
    )
}

internal fun buildConfirmationUiState(
    recipient: Chat,
    sources: List<Uri>,
    staged: List<SharedMedia>,
    outcomes: Map<Int, ShareSendOutcome>,
    isSending: Boolean,
    canReceiveMedia: Boolean?,
): ShareConfirmationUiState {
    val isPreparing = staged.size < sources.size
    val unsentCount = staged.indices.count { staged[it] is SharedMedia.Ready && outcomes[it] != ShareSendOutcome.SENT }

    return ShareConfirmationUiState(
        recipient = recipient.toRecipientUi(),
        media = sources.mapIndexed { position, source ->
            staged.getOrNull(position).toMediaUi(position, source, outcomes[position])
        }.toImmutableList(),
        notices = buildNotices(staged, outcomes, canReceiveMedia).toImmutableList(),
        sendAction = ShareSendActionUiModel(
            isRetry = ShareSendOutcome.FAILED in outcomes.values,
            enabled = canReceiveMedia == true && unsentCount > 0,
            loading = isPreparing || isSending || canReceiveMedia == null,
        ),
    )
}

private fun SharedMedia?.toMediaUi(position: Int, source: Uri, outcome: ShareSendOutcome?): SharedMediaUiModel {
    return SharedMediaUiModel(
        key = position.toString(),
        previewUri = when (this) {
            null -> source
            is SharedMedia.Rejected -> null
            is SharedMedia.Ready -> stagedUri
        },
        isVideo = this is SharedMedia.Ready && isVideo(),
        status = when (this) {
            null -> SharedMediaStatus.PREPARING
            is SharedMedia.Rejected -> SharedMediaStatus.REJECTED
            is SharedMedia.Ready -> outcome.toMediaStatus()
        },
    )
}

private fun ShareSendOutcome?.toMediaStatus(): SharedMediaStatus = when (this) {
    null -> SharedMediaStatus.READY
    ShareSendOutcome.SENDING -> SharedMediaStatus.SENDING
    ShareSendOutcome.SENT -> SharedMediaStatus.SENT
    ShareSendOutcome.FAILED -> SharedMediaStatus.FAILED
}

private fun buildNotices(
    staged: List<SharedMedia>,
    outcomes: Map<Int, ShareSendOutcome>,
    canReceiveMedia: Boolean?,
): List<ShareNoticeUiModel> = buildList {
    if (canReceiveMedia == false) add(ShareNoticeUiModel.RecipientUnavailable)

    val reasons = staged.filterIsInstance<SharedMedia.Rejected>().map { it.reason }

    val unsupported = reasons.count { it is SharedMedia.RejectionReason.Unsupported }
    if (unsupported > 0) add(ShareNoticeUiModel.Unsupported(unsupported))

    val tooLarge = reasons.filterIsInstance<SharedMedia.RejectionReason.TooLarge>()
    if (tooLarge.isNotEmpty()) add(ShareNoticeUiModel.TooLarge(tooLarge.size, tooLarge.first().maxSize.inWholeMegabytes))

    val unreadable = reasons.count { it is SharedMedia.RejectionReason.Unreadable }
    if (unreadable > 0) add(ShareNoticeUiModel.Unreadable(unreadable))

    val failed = outcomes.values.count { it == ShareSendOutcome.FAILED }
    if (failed > 0) add(ShareNoticeUiModel.SendFailed(failed))
}
