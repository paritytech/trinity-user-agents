package io.paritytech.polkadotapp.feature_chats_impl.data.declarations

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.annotations.EnumIndex
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.ChatMessageContentLocal
import kotlinx.serialization.Serializable

// The preview layout of `chat_room_declarations` as an earlier build wrote it, with the stored content of a message in
// a preview message. The core's chat room rules write and read this table now; the host reads these classes only for a
// stored preview that holds such a message, which the core cannot read.

@Serializable
class ChatRoomPreviewLocal(
    val timestamp: Long?,
    val badge: ChatRoomBadgeLocal?,
    val lastMessage: PreviewMessageLocal?,
    val lastReaction: PreviewReactionLocal?,
    val unseenReactions: Int,
    val pinned: Boolean,
    val activity: ChatRoomActivityLocal?,
)

/** The first stored layout of a preview. It has no [ChatRoomPreviewLocal.pinned] and no [ChatRoomPreviewLocal.activity]. */
@Serializable
class ChatRoomPreviewFirstLayoutLocal(
    val timestamp: Long?,
    val badge: ChatRoomBadgeLocal?,
    val lastMessage: PreviewMessageLocal?,
    val lastReaction: PreviewReactionLocal?,
    val unseenReactions: Int,
)

@Serializable
class ChatRoomActivityLocal(val text: String, val ongoing: Boolean)

@Serializable
sealed interface ChatRoomBadgeLocal {
    /** Never written. A stored preview that holds it shows no badge. */
    @Serializable
    @EnumIndex(0)
    object Hidden : ChatRoomBadgeLocal

    @Serializable
    @EnumIndex(1)
    class UnreadCount(val count: Int) : ChatRoomBadgeLocal

    @Serializable
    @EnumIndex(2)
    class Image(val icon: String) : ChatRoomBadgeLocal
}

@Serializable
class PreviewMessageLocal(
    val messageId: String,
    val participantId: String,
    val timestamp: Long,
    val content: ChatMessageContentLocal,
    val status: PreviewMessageStatusLocal,
    val replyTo: String?,
    val editedAt: Long?,
    val request: Boolean,
)

@Serializable
enum class PreviewMessageStatusLocal { PREPARING, SENT, DELIVERED, READ, FAILED }

@Serializable
class PreviewReactionLocal(val emoji: String, val byUser: Boolean, val message: PreviewMessageLocal?, val removed: Boolean)
