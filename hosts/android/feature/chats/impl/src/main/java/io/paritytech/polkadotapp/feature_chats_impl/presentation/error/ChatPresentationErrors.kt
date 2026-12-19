package io.paritytech.polkadotapp.feature_chats_impl.presentation.error

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.common.presentation.ui.errors.PresentationError
import io.paritytech.polkadotapp.common.presentation.ui.errors.PresentationThrowable
import io.paritytech.polkadotapp.common.presentation.ui.errors.StringResPresentationError
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.AttachmentError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.ChatRequestError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MediaShareError
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.ReclaimHandedOffCoinsError
import io.paritytech.polkadotapp.common.R as RCommon

fun AttachmentError.toPresentationError(): PresentationThrowable = when (this) {
    is AttachmentError.FileTooLarge -> FileTooLargePresentationError(maxSize, this)

    is AttachmentError.Unknown -> UnexpectedPresentationError(this)
}

fun ChatRequestError.toPresentationError(): PresentationThrowable = when (this) {
    ChatRequestError.ContactNotFound -> ContactNotFoundPresentationError(this)

    is ChatRequestError.Unknown -> UnexpectedPresentationError(this)
}

fun MediaShareError.toPresentationError(): PresentationThrowable = when (this) {
    MediaShareError.NoAccount -> MediaShareNoAccountPresentationError(this)

    MediaShareError.NothingToShare -> NothingToSharePresentationError(this)

    is MediaShareError.Unknown -> UnexpectedPresentationError(this)
}

fun ReclaimHandedOffCoinsError.toPresentationError(): PresentationThrowable = when (this) {
    ReclaimHandedOffCoinsError.ClaimWindowOpen -> ClaimWindowOpenPresentationError(this)

    ReclaimHandedOffCoinsError.NothingToReclaim -> NothingToReclaimPresentationError(this)

    is ReclaimHandedOffCoinsError.Unknown -> UnexpectedPresentationError(this)
}

class ClaimWindowOpenPresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.chat_payment_reclaim_error_claim_window_open)

class NothingToReclaimPresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.chat_payment_reclaim_error_nothing_to_reclaim)

class MediaShareNoAccountPresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.share_to_chat_error_no_account)

class NothingToSharePresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.share_to_chat_error_nothing_to_share)

class ContactNotFoundPresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.chat_error_contact_not_found)

class QuotedMessageUnavailablePresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.chat_error_quoted_message_unavailable)

class MessageNotSentPresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.chat_error_message_not_sent)

class MessageUnconfirmedPresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.chat_error_message_unconfirmed)

// Carries the limit the size check actually enforced, so the message can never drift from it.
class FileTooLargePresentationError(
    private val maxSize: InformationSize,
    cause: Throwable,
) : PresentationThrowable(cause) {
    @Composable
    override fun message(): String {
        return stringResource(RCommon.string.chat_error_attachment_too_large, maxSize.inWholeMegabytes)
    }
}

// The call could not start rather than failed, so there is no cause to carry.
class BusyInAnotherChatPresentationError :
    PresentationThrowable(cause = null),
    PresentationError by StringResPresentationError(RCommon.string.chat_call_busy_in_another_chat)

class PeerLeftChatPresentationError(
    private val peerUsername: String,
) : PresentationThrowable(cause = null) {
    @Composable
    override fun message(): String {
        return stringResource(RCommon.string.chat_user_left_chat, peerUsername)
    }
}

class SaveToGalleryFailedPresentationError(cause: Throwable) :
    PresentationThrowable(cause),
    PresentationError by StringResPresentationError(RCommon.string.chat_media_viewer_save_failed)
