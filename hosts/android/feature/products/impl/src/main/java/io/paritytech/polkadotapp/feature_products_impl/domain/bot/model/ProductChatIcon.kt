package io.paritytech.polkadotapp.feature_products_impl.domain.bot.model

import uniffi.truapi.ImageSource
import uniffi.truapi.NativeChatFieldException
import uniffi.truapi.chatRoomIconText
import uniffi.truapi.screenChatIcon

/**
 * A room icon a product registered, checked by the core's chat icon rules. [fromString] and [fromCoreImage] are the
 * only ways to make one, so nothing that holds one needs to check it again.
 */
@JvmInline
value class ProductChatIcon private constructor(val value: String) {
    companion object {
        /** Null when the product gave no icon, and a failure when the core refuses the one it gave. */
        fun fromString(icon: String?): Result<ProductChatIcon?> {
            val screened = try {
                screenChatIcon(icon.orEmpty())
            } catch (refused: NativeChatFieldException.Refused) {
                return Result.failure(IllegalArgumentException(refused.reason))
            }

            return Result.success(screened.takeIf(String::isNotEmpty)?.let(::ProductChatIcon))
        }

        /**
         * The icon of an image the core already accepted, as a `data:` URL. Its Base64 text can exceed the text
         * limit of [fromString], so it is not screened again. Null for no icon, and for a Bulletin or archive image,
         * which this host does not resolve.
         */
        fun fromCoreImage(icon: ImageSource?): ProductChatIcon? = when (icon) {
            is ImageSource.Inline -> chatRoomIconText(icon).takeIf(String::isNotEmpty)?.let(::ProductChatIcon)
            is ImageSource.Bulletin, is ImageSource.Archive, null -> null
        }
    }
}
