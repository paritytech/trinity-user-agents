package io.paritytech.polkadotapp.feature_chats_impl.domain.error

/** The host cannot tell whether the product took a message or an edit of the user. Nothing sends it again. */
class MessageOutcomeUnknownError : Throwable("the product may or may not have taken the message")
