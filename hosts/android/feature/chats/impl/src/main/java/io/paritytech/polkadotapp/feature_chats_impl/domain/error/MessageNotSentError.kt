package io.paritytech.polkadotapp.feature_chats_impl.domain.error

/** The store refused a message or an edit of the user before it kept anything. */
class MessageNotSentError(cause: Throwable) : Throwable("the store kept nothing of the message", cause)
