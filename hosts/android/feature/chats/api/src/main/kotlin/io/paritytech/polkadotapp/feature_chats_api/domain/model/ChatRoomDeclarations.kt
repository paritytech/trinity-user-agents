package io.paritytech.polkadotapp.feature_chats_api.domain.model

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.decodeChatRoomConfig

/**
 * What a product declared for one of its rooms (Chat Extension v2). The host keeps it, so the chat
 * list and the room screen can draw the room without the product worker. The configuration and the
 * preview are the bytes that the core's chat room rules encode and read. A null part means that the
 * product declared nothing for it, and the host default applies.
 */
data class ChatRoomDeclarations(
    val storedConfig: DataByteArray?,
    /** Increases by one at each configuration that the product changes. */
    val configGeneration: Long,
    val metadata: ChatRoomMetadataModel,
    /** The preview bytes, which the core's chat list rules read. */
    val storedPreview: DataByteArray?,
) {
    /** The declared configuration, or null when the product declared none that decodes. */
    val config: ChatRoomConfig?
        get() = storedConfig?.let { decodeChatRoomConfig(it.value) }
}

/** The description of a room. The name stays with the room itself. */
data class ChatRoomMetadataModel(
    val description: String?,
    /** The text that the room screen shows while the room has no messages. Null shows nothing. */
    val placeholder: String?,
)

/** An activity of a room, for example "Ben is typing" (`ChatRoomActivity`). */
data class ChatRoomActivityModel(
    val text: String,
    /** The activity continues, so the row animates the line. */
    val ongoing: Boolean,
)
