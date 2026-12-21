package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.common.domain.model.Timestamp
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatPreviewRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order

data class ChatSummary(
    val chatId: ChatId,
    val preview: ChatPreview,
    val order: Order,
    val badge: ChatSummaryBadge,
    val timestamp: Timestamp,
    val lastMessageSortOrder: Long?,
    val roomMetadata: RoomMetadata,
    val hasUnseenReaction: Boolean,
    /** The line that the row shows in place of its preview line. Only a product room has one. */
    val activity: ChatRoomActivityModel? = null,
    /** The time a product declares for the row, or its newest stored message time when it has no native sequence. */
    val productTime: Long? = null,
    /** The row is served by the Rust product-room store, so its tie-break and time are its own. */
    val fromProductStore: Boolean = false,
    /** The stored preview bytes, for a reaction line with no message id. */
    val storedPreview: ByteArray? = null,
    // TODO this is a workaround to efficiently get access to the custom renderer
    // Previously we have fetched renderers map separately but not it requires extra db access (read all rooms)
    // Ideally we should have a separate ChatPreview model for what DataProvider outputs and what ChatListInteractor constructs,
    // so we can return customPreviewRenderer in ChatPreview from ChatListInteractor instead of storing it here
    // Will only be non null when preview is ChatPreview.Custom
    val customPreviewRenderer: CustomChatPreviewRenderer<*>?
)

data class LastMessageSummary(
    val chatId: ChatId,
    val lastMessage: ChatMessage?,
    val lastMessageSortOrder: Long?,
    val unseenCount: Int,
    val hasUnseenReaction: Boolean,
    val chatCreatedAt: Long,
    val roomMetadata: RoomMetadata,
    val storedConfig: ByteArray? = null,
    val storedPreview: ByteArray? = null,
    val fromProductStore: Boolean = false,
)
