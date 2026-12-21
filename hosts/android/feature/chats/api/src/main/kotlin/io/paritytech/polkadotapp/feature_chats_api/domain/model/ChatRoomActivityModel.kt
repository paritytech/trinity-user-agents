package io.paritytech.polkadotapp.feature_chats_api.domain.model

/** A line that a product room shows in place of its preview line, for example "Ben is typing". */
data class ChatRoomActivityModel(
    val text: String,
    /** The activity continues, so the row animates the line. */
    val ongoing: Boolean,
)
