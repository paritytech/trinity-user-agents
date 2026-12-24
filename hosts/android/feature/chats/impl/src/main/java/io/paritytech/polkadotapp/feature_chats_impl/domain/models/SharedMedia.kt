package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import android.net.Uri
import io.paritytech.polkadotapp.common.utils.InformationSize

sealed interface SharedMedia {
    val source: Uri

    data class Ready(
        override val source: Uri,
        val position: Int,
        val stagedUri: Uri,
        val mimeType: String,
        val size: InformationSize,
    ) : SharedMedia

    data class Rejected(
        override val source: Uri,
        val reason: RejectionReason,
    ) : SharedMedia

    sealed interface RejectionReason {
        data object Unsupported : RejectionReason

        data object Unreadable : RejectionReason

        data class TooLarge(val maxSize: InformationSize) : RejectionReason
    }
}

fun SharedMedia.Ready.isVideo(): Boolean = mimeType.startsWith(VIDEO_MIME_PREFIX)

fun isImageMimeType(mimeType: String): Boolean = mimeType.startsWith(IMAGE_MIME_PREFIX)

private const val IMAGE_MIME_PREFIX = "image/"
private const val VIDEO_MIME_PREFIX = "video/"
private const val GENERIC_BINARY_MIME_TYPE = "application/octet-stream"
private const val WILDCARD_MIME_SUFFIX = "/*"

// The intent's type covers the whole batch, so it is only trusted when it names a concrete type.
fun resolveShareableMimeType(
    providerType: String?,
    declaredType: String?,
    extensionType: String?,
): String? {
    val knownType = providerType?.takeUnless { it == GENERIC_BINARY_MIME_TYPE }
        ?: declaredType?.takeUnless { it.endsWith(WILDCARD_MIME_SUFFIX) }
        ?: extensionType

    return knownType?.takeIf { it.startsWith(IMAGE_MIME_PREFIX) || it.startsWith(VIDEO_MIME_PREFIX) }
}
