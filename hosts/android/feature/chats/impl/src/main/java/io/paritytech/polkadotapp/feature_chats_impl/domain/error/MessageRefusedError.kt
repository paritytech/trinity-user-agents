package io.paritytech.polkadotapp.feature_chats_impl.domain.error

/** The product did not take a message or an edit of the user, or never received it. A refusal notice already said so. */
class MessageRefusedError : Throwable("the product did not take the message")
