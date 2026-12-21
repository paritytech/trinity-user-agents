package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import dagger.Lazy
import io.parity.truapi.HostCoreStorage
import io.parity.truapi.HostStorage
import io.paritytech.polkadotapp.common.data.storage.preferences.encrypted.EncryptedPreferences
import uniffi.truapi.HostLocalStorageReadException
import uniffi.truapi.HostRejection
import uniffi.truapi.NativeCoreStorage
import uniffi.truapi.ProductId

/**
 * Product-scoped storage for the Rust core, encrypted at rest.
 *
 * Reads go to the product the core named as the key's owner, which is another
 * product on a granted foreign read. Writes and clears stay in [productId]'s
 * namespace.
 */
class EncryptedHostStorage(
    private val preferences: EncryptedPreferences,
    private val productId: ProductId,
) : HostStorage {
    override suspend fun read(key: String): ByteArray? = readValue(preferences, "${productStorageNamespace(ownerOf(key))}/$key")

    override suspend fun write(key: String, value: ByteArray) {
        writeValue(preferences, qualify(key), value)
            ?.let { throw storageFailure("product storage: $it") }
    }

    override suspend fun clear(key: String) {
        runCatching { preferences.removeKey(qualify(key)) }
            .getOrElse { throw storageFailure("failed to clear product storage key: ${it.message}") }
    }

    private fun qualify(key: String) = "${productStorageNamespace(productId)}/$key"

    private fun ownerOf(key: String): ProductId = productStorageKeyOwner(key) ?: productId
}

/**
 * Core-owned storage for auth sessions, pairing identity, permission
 * decisions and Remote Config overrides.
 *
 * Deliberately *not* product-scoped. The pairing identity belongs to the user,
 * not to a product, and scoping it per product would make every product demand
 * its own pairing. The core disambiguates internally through the SCALE-encoded
 * `CoreStorageKey` it passes here.
 */
class EncryptedHostCoreStorage private constructor(
    private val preferences: Lazy<EncryptedPreferences>,
    private val access: Access,
) : NativeCoreStorage {
    private enum class Access { RUNTIME, REMOTE_CONFIG }

    override fun read(key: ByteArray): ByteArray? {
        val field = qualify(key)
        if (access == Access.RUNTIME) return readValue(preferences.get(), field)

        // Treating an unreadable map as absent would let the next edit overwrite every other override.
        return runCatching {
            val storage = preferences.get()
            if (storage.hasKey(field)) checkNotNull(readValue(storage, field)) else null
        }.getOrElse { throw HostRejection.Rejected("failed to read core storage key") }
    }

    override fun write(key: ByteArray, value: ByteArray) = persist(qualify(key), value)

    override fun clear(key: ByteArray) = persist(qualify(key), null)

    private fun persist(field: String, value: ByteArray?) {
        if (access == Access.REMOTE_CONFIG) return commit(field, value?.tagged())

        if (value == null) {
            runCatching { preferences.get().removeKey(field) }
                .getOrElse { throw HostRejection.Rejected("failed to clear core storage key: ${it.message}") }
        } else {
            writeValue(preferences.get(), field, value)
                ?.let { throw HostRejection.Rejected("core storage: $it") }
        }
    }

    private fun commit(field: String, tagged: String?) {
        val saved = runCatching { preferences.get().putEncryptedStringNow(field, tagged) }.getOrDefault(false)
        if (!saved) throw HostRejection.Rejected("failed to persist core storage key")
    }

    private fun qualify(key: ByteArray) = "truapi/core/${key.toHex()}"

    companion object {
        fun forRemoteConfig(preferences: Lazy<EncryptedPreferences>): NativeCoreStorage =
            EncryptedHostCoreStorage(preferences, Access.REMOTE_CONFIG)

        fun forRuntime(preferences: EncryptedPreferences): HostCoreStorage {
            val storage = EncryptedHostCoreStorage({ preferences }, Access.RUNTIME)
            return object : HostCoreStorage {
                override suspend fun read(key: ByteArray) = storage.read(key)

                override suspend fun write(key: ByteArray, value: ByteArray) = storage.write(key, value)

                override suspend fun clear(key: ByteArray) = storage.clear(key)
            }
        }
    }
}

/**
 * Secrets the core keeps encrypted at rest, apart from its core storage slots.
 * Shared preferences are excluded from backups, and the AndroidKeyStore key
 * wrapping them never leaves the device.
 *
 * Unlike core storage, a stored value that no longer decrypts is an error, not
 * a miss: the core must not mistake an unreadable secret for an unknown key.
 */
class EncryptedHostValues(
    private val preferences: EncryptedPreferences,
) {
    suspend fun read(key: ByteArray): ByteArray? {
        val field = qualify(key)
        if (!preferences.hasKey(field)) return null
        return readValue(preferences, field)
            ?: throw HostRejection.Rejected("encrypted storage: $field is stored but does not decrypt")
    }

    // The core records what a secret belongs to right after this returns, so
    // the secret must already be on disk.
    suspend fun write(key: ByteArray, value: ByteArray) {
        writeValue(preferences, qualify(key), value, persist = ::persistNow)
            ?.let { throw HostRejection.Rejected("encrypted storage: $it") }
    }

    private fun persistNow(field: String, tagged: String) {
        check(preferences.putEncryptedStringNow(field, tagged)) { "not written to disk" }
    }

    fun delete(key: ByteArray) {
        runCatching { preferences.removeKey(qualify(key)) }
            .getOrElse { throw HostRejection.Rejected("encrypted storage: failed to delete: ${it.message}") }
    }

    private fun qualify(key: ByteArray) = "$ENCRYPTED_NAMESPACE/${key.toHex()}"

    private companion object {
        const val ENCRYPTED_NAMESPACE = "truapi/encrypted"
    }
}

/** Namespace for one product's core-facing local storage. */
fun productStorageNamespace(productId: ProductId): String = "truapi/product/$productId"

private const val PRODUCT_STORAGE_KEY_PREFIX = "truapi:product-storage:v1:"

/** Mirrors `ProductStorageKey::decode` in truapi: `truapi:product-storage:v1:<byte length>:<product id>:<key>`. */
internal fun productStorageKeyOwner(key: String): ProductId? {
    if (!key.startsWith(PRODUCT_STORAGE_KEY_PREFIX)) return null
    val rest = key.removePrefix(PRODUCT_STORAGE_KEY_PREFIX).encodeToByteArray()
    val colon = rest.indexOf(':'.code.toByte()).takeIf { it > 0 } ?: return null
    val length = rest.decodeToString(0, colon).toIntOrNull()?.takeIf { it > 0 } ?: return null
    val start = colon + 1
    if (length > rest.size - start - 1 || rest[start + length] != ':'.code.toByte()) return null
    val productIdValue = runCatching { rest.decodeToString(start, start + length, throwOnInvalidSequence = true) }.getOrNull()
        ?: return null
    return ProductId.parse(productIdValue).getOrNull()
}

/**
 * `EncryptionUtil` reports both a failed encrypt and a failed decrypt by
 * returning an empty string, and it also refuses to encrypt an empty input, so
 * a write that silently failed is otherwise indistinguishable from a value that
 * is legitimately empty. Tagging the plaintext makes the two tellable apart: an
 * untagged read is a failure and must surface as a miss rather than as empty
 * bytes the core would treat as real.
 */
private const val VALUE_TAG = "v1:"

private fun ByteArray.tagged() = VALUE_TAG + toHex()

private fun readValue(preferences: EncryptedPreferences, key: String): ByteArray? {
    val stored = preferences.getDecryptedString(key) ?: return null
    if (!stored.startsWith(VALUE_TAG)) return null
    return decodeOrNull(stored.removePrefix(VALUE_TAG))
}

/** Returns null on success, or a reason to report to the core. */
private fun writeValue(
    preferences: EncryptedPreferences,
    key: String,
    value: ByteArray,
    persist: (String, String) -> Unit = preferences::putEncryptedString,
): String? {
    val tagged = value.tagged()
    val failure = runCatching { persist(key, tagged) }.exceptionOrNull()
    if (failure != null) return "failed to persist $key: ${failure.message}"

    // The encrypt path swallows its own exceptions, so the only reliable
    // signal that the value landed is reading it back.
    return if (preferences.getDecryptedString(key) == tagged) null else "failed to persist $key"
}

private fun storageFailure(reason: String): HostLocalStorageReadException =
    HostLocalStorageReadException.Unknown(reason)

@OptIn(ExperimentalStdlibApi::class)
private fun ByteArray.toHex(): String = toHexString()

@OptIn(ExperimentalStdlibApi::class)
private fun decodeOrNull(hex: String?): ByteArray? =
    hex?.let { runCatching { it.hexToByteArray() }.getOrNull() }
