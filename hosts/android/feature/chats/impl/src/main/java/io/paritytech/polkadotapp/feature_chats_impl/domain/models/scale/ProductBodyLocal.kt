package io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.annotations.EnumIndex
import kotlinx.serialization.Serializable

// These types keep the field order of the Chat Extension v2 wire types (`v01::chat`). Any change to them requires a
// content migration. The indices are the stored ones: a removed kind keeps its index unused, so the index of a kept
// kind never moves.

@Serializable
sealed interface ProductMessageBodyLocal {
    @Serializable
    @EnumIndex(0)
    class RichText(val text: String?, val media: List<ChatMediaItemLocal>) : ProductMessageBodyLocal
}

@Serializable
sealed interface ChatMediaItemLocal {
    @Serializable
    @EnumIndex(0)
    class Image(val resource: ChatResourceLocal, val meta: ChatMediaMetaLocal) : ChatMediaItemLocal

    @Serializable
    @EnumIndex(1)
    class Video(val resource: ChatResourceLocal, val meta: ChatMediaMetaLocal) : ChatMediaItemLocal

    @Serializable
    @EnumIndex(2)
    class File(val resource: ChatResourceLocal, val meta: ChatMediaMetaLocal, val fileName: String) : ChatMediaItemLocal
}

/** The wire meta ends with `duration_ms`, which a stored body does not keep: a video of a kept message has no length. */
@Serializable
class ChatMediaMetaLocal(
    val mimeType: String,
    val sizeBytes: Long?,
    val width: Int?,
    val height: Int?,
    val placeholder: String?,
    val alt: String?,
)

/** Index 4 is not the index of the wire `Hop`: indices 0 to 3 are unused. */
@Serializable
sealed interface ChatResourceLocal {
    /** [size] holds the bits of a `u64`. */
    @Serializable
    @EnumIndex(4)
    class Hop(val identifier: ByteArray, val ticket: ByteArray, val node: String, val size: Long) : ChatResourceLocal
}
