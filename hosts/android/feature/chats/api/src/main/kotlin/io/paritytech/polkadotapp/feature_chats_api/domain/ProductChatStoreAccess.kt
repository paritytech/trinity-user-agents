package io.paritytech.polkadotapp.feature_chats_api.domain

import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatStore
import uniffi.truapi.ProductId
import java.io.File

/**
 * The one Rust chat store handle shared by the core runtime, the app's product-room readers and
 * the legacy import. The store lives in a backup-excluded file and is opened once per process.
 */
interface ProductChatStoreAccess {
    /** The backup-excluded chat database file. Its parent directory exists after this call. */
    fun chatDatabaseFile(): File

    /**
     * Open the store and import existing native product rooms once, waiting for the first call's
     * work. Returns null when the store could not open or its legacy rooms could not be read, in
     * which case product rooms fail closed instead of falling back to the native writer.
     */
    suspend fun awaitStore(): NativeChatStore?

    /**
     * How the Rust store sees a legacy native product room after the import: `IMPORTED` when
     * the store owns it, `BLOCKED` when it stays native read-only, `PENDING` when a transient
     * import failure waits for a later launch, and `null` when no such legacy room was found.
     * Call after [awaitStore].
     */
    fun legacyRoomOwnership(productId: ProductId, roomId: String): LegacyRoomOwnership?
}

/**
 * Whether a legacy product room stays native read-only: its import is permanently blocked or
 * waits for a retry on a later launch. Imported rooms and rooms with no legacy row return false.
 */
fun ProductChatStoreAccess.isReadOnlyRoom(productId: ProductId, roomId: String): Boolean =
    when (legacyRoomOwnership(productId, roomId)) {
        LegacyRoomOwnership.BLOCKED, LegacyRoomOwnership.PENDING -> true
        else -> false
    }

/** What the legacy native product-room preferences held for one room. */
sealed interface LegacyProductRoomFooter {
    /** The room had no stored footer, which means the text input. */
    data object Missing : LegacyProductRoomFooter

    /** The stored footer decoded. */
    data class Stored(val footer: ChatRoomFooter) : LegacyProductRoomFooter

    /** The stored footer could not be decoded, so the room cannot be imported faithfully. */
    data object Malformed : LegacyProductRoomFooter
}

/** The native data a legacy product room needs beyond the Room rows the import reads itself. */
interface LegacyProductChatSource {
    /** The room footer kept in the native product-room preferences. */
    fun roomFooter(productId: ProductId, roomId: String): LegacyProductRoomFooter

    /** The display name of the product, for a legacy room stored without one. */
    suspend fun productName(productId: ProductId): String?
}
