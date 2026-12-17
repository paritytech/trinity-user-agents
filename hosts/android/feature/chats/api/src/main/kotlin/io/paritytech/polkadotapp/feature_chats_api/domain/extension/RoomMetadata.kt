package io.paritytech.polkadotapp.feature_chats_api.domain.extension

class RoomMetadata(
    val name: String?,
    val icon: String?,
    val description: String? = null,
    /** The text that the room shows while it holds no messages. */
    val placeholder: String? = null,
)

class DefaultRoomMetadata(
    val name: String,
    val icon: String?,
)
