package io.paritytech.polkadotapp.feature_chats_impl.domain.models

/**
 * What the user can do with a message of theirs that cannot reach the product. The core keeps it in its outbox until
 * the user acts; they can always discard it.
 */
data class ChatFailedSend(
    /** Sending it again under its id can succeed. */
    val canRetry: Boolean,
    /** The room changed before the product had it: only its text can go again, as a new message. */
    val canSendAgain: Boolean,
)
