package io.paritytech.polkadotapp.feature_chats_api.domain.model

import uniffi.truapi.ProductId

private const val PRODUCT_CHAT_EXTENSION_PREFIX = "ProductBot_"

/** Escape the port separator in development ids. A literal colon starts the room id. */
fun productChatExtensionId(productId: ProductId): ChatExtensionId =
    "$PRODUCT_CHAT_EXTENSION_PREFIX${productId.value.replace(":", "%3A")}"

/** The product a chat extension id names, or null when it does not name a valid product. */
fun productIdFromChatExtensionId(extensionId: ChatExtensionId): ProductId? {
    if (!extensionId.startsWith(PRODUCT_CHAT_EXTENSION_PREFIX)) return null
    val value = extensionId.removePrefix(PRODUCT_CHAT_EXTENSION_PREFIX)
    if (value.isEmpty()) return null
    return ProductId.parse(value.replace("%3A", ":")).getOrNull()
        ?.takeIf { productChatExtensionId(it) == extensionId }
}

/** A product room named by a chat id. */
data class ProductRoomRef(
    val productId: ProductId,
    val roomId: String,
    val extensionId: ChatExtensionId,
)

/**
 * The product room a chat id names, or null for a contact chat, a roomless extension chat, or an
 * extension that is not a product. The room id is kept verbatim.
 */
fun ChatId.toProductRoomRef(): ProductRoomRef? {
    val variant = chatVariant() as? ChatVariant.Extension ?: return null
    val roomId = variant.subRoomId?.takeIf { it.isNotEmpty() } ?: return null
    val productId = productIdFromChatExtensionId(variant.extensionId) ?: return null
    if (this != ChatId.forExtensionRoom(variant.extensionId, roomId)) return null
    return ProductRoomRef(productId = productId, roomId = roomId, extensionId = variant.extensionId)
}

fun ChatId.isProductRoomChat(): Boolean = toProductRoomRef() != null
