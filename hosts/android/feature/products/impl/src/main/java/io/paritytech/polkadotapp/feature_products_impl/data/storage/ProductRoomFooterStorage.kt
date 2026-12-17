package io.paritytech.polkadotapp.feature_products_impl.data.storage

import com.google.gson.Gson
import com.google.gson.JsonObject
import io.novasama.substrate_sdk_android.extensions.fromHex
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductRoomFooter
import timber.log.Timber
import uniffi.truapi.ChatCustomMessage
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ProductId
import javax.inject.Inject

private const val PREFS_KEY_PREFIX = "ProductRoomFooters"

/**
 * The legacy footer preferences of a product, read only by the one-time native-to-Rust import.
 * Product-room footers are written by the product into the Rust chat store once imported.
 */
interface ProductRoomFooterStorage {
    /** Reads one room footer for the legacy import, telling a missing footer from a malformed one. */
    fun readForImport(productId: ProductId, roomId: String): LegacyProductRoomFooter
}

class RealProductRoomFooterStorage @Inject constructor(
    private val preferences: Preferences,
    private val gson: Gson,
) : ProductRoomFooterStorage {
    override fun readForImport(productId: ProductId, roomId: String): LegacyProductRoomFooter {
        val stored = preferences.getString(prefsKey(productId)) ?: return LegacyProductRoomFooter.Missing
        return try {
            val entries = requireNotNull(gson.fromJson(stored, Array<JsonObject?>::class.java))
            var target: ChatRoomFooter? = null
            for (entry in entries) {
                val id = requireNotNull(entry).stringField("roomId")
                require(id.isNotBlank())
                if (id == roomId) target = entry.toCoreFooter()
            }
            target?.let(LegacyProductRoomFooter::Stored) ?: LegacyProductRoomFooter.Missing
        } catch (error: Exception) {
            Timber.w(error, "Malformed room footer for %s/%s", productId.value, roomId)
            LegacyProductRoomFooter.Malformed
        }
    }

    private fun prefsKey(productId: ProductId) = "$PREFS_KEY_PREFIX.${productId.value}"
}

private fun JsonObject.stringField(name: String): String {
    val field = requireNotNull(get(name))
    require(field.isJsonPrimitive && field.asJsonPrimitive.isString)
    return field.asString
}

private fun JsonObject.toCoreFooter(): ChatRoomFooter = when (stringField("kind")) {
    "Empty" -> ChatRoomFooter.Empty
    "Card" -> ChatRoomFooter.Card(
        ChatCustomMessage(
            messageType = stringField("messageType").also { require(it.isNotBlank()) },
            payload = stringField("payloadHex").fromHex(),
        )
    )
    else -> error("Unknown room footer kind")
}
