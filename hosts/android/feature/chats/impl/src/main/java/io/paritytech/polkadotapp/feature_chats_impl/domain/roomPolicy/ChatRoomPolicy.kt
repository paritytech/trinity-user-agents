package io.paritytech.polkadotapp.feature_chats_impl.domain.roomPolicy

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomPreviewModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import uniffi.truapi.ChatListRow
import uniffi.truapi.ChatListRowFacts
import uniffi.truapi.chatListRow

/**
 * What a product room offers. The core's chat room rules derive it from the declarations of the product and the
 * host defaults.
 */
data class ChatRoomPolicy(
    val storedConfig: DataByteArray?,
    val storedPreview: DataByteArray?,
    /** A preview whose messages the core cannot read. The row takes its messages from here. */
    val legacyPreview: ChatRoomPreviewModel?,
    val description: String?,
    /** The text that the room screen shows while the room has no messages. */
    val placeholder: String?,
    /** Changes at each configuration change that the product makes. */
    val configGeneration: Long,
) {
    /** The chat list row of the room, from the declarations and what the host counts in the room. */
    fun listRow(hostUnreadCount: Int, hostUnseenReaction: Boolean): ChatListRow = chatListRow(
        ChatListRowFacts(
            storedConfig = storedConfig?.value,
            storedPreview = storedPreview?.value,
            layout = ProductRoomRules.layout,
            hostUnreadCount = hostUnreadCount.coerceAtLeast(0).toUInt(),
            hostUnseenReaction = hostUnseenReaction,
        ),
    )

    companion object {
        /** The policy of a product room that declares nothing. */
        val Defaults = ChatRoomPolicy(
            storedConfig = null,
            storedPreview = null,
            legacyPreview = null,
            description = null,
            placeholder = null,
            configGeneration = 0,
        )

        fun from(declarations: ChatRoomDeclarations?): ChatRoomPolicy {
            if (declarations == null) return Defaults

            return ChatRoomPolicy(
                storedConfig = declarations.storedConfig,
                storedPreview = declarations.storedPreview,
                legacyPreview = declarations.legacyPreview,
                description = declarations.metadata.description,
                placeholder = declarations.metadata.placeholder,
                configGeneration = declarations.configGeneration,
            )
        }
    }
}
