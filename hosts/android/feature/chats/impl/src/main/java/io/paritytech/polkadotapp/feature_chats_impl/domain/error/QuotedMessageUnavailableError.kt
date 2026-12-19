package io.paritytech.polkadotapp.feature_chats_impl.domain.error

class QuotedMessageUnavailableError : Throwable("the quoted message is no longer in the room")
