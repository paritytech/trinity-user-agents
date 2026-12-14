package io.paritytech.polkadotapp.feature_chats_api.domain.model

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomMessage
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
    /** The preview in the layout of `ProductRoomRules.layout`, which the core's chat list rules read. */
    val storedPreview: DataByteArray?,
    /**
     * A preview stored with the message content of the app, which the core cannot read. [storedPreview] then holds
     * the same preview without its messages, and this one gives the messages that the row shows.
     */
    val legacyPreview: ChatRoomPreviewModel?,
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

/** A preview stored with the message content of the app (`ChatRoomPreview`). Only read: the host writes the core's layout. */
data class ChatRoomPreviewModel(
    /** Milliseconds since the Unix epoch. Null uses the time of the last message. */
    val timestamp: Long?,
    /** Null keeps the unread count of the host. */
    val badge: ChatRoomBadgeModel?,
    /** The newest message that the user sees in the room. The row draws its preview line from it. */
    val lastMessage: ProductRoomMessage?,
    /** The newest event of the room when it is a reaction newer than [lastMessage]. */
    val lastReaction: ChatPreviewReactionModel?,
    /** The number of reactions that the user did not see yet. */
    val unseenReactions: Int,
    /** The chat list shows the room above the rooms that are not pinned. */
    val pinned: Boolean,
    /** A line that replaces the preview line of the row. Null shows the preview line. */
    val activity: ChatRoomActivityModel?,
)

/** An activity of a room, for example "Ben is typing" (`ChatRoomActivity`). */
data class ChatRoomActivityModel(
    val text: String,
    /** The activity continues, so the row animates the line. */
    val ongoing: Boolean,
)

/** A reaction that is the newest event of a room (`ChatPreviewReaction`). */
data class ChatPreviewReactionModel(
    val emoji: String,
    /** True: the user reacted. False: another participant of the room did. */
    val byUser: Boolean,
    /** The message the reaction is on, when the product still has it. */
    val message: ProductRoomMessage?,
    /** The newest event is the removal of this reaction. */
    val removed: Boolean,
)

sealed interface ChatRoomBadgeModel {
    /** Zero shows no badge. */
    data class Count(val count: Int) : ChatRoomBadgeModel

    /** An image in place of the unread count: an https URL or an inline `data:` image. */
    data class Image(val icon: String) : ChatRoomBadgeModel
}
