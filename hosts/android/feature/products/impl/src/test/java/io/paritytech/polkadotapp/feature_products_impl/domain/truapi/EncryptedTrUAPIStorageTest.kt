package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.storage.preferences.encrypted.EncryptedPreferences
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.HostLocalStorageReadException
import uniffi.truapi.HostRejection
import uniffi.truapi.ProductId

class EncryptedTrUAPIStorageTest {
    private val prefs = FakeEncryptedPreferences()

    @Test
    fun `an empty value is a value, not a miss`() = runTest {
        val storage = EncryptedHostStorage(prefs, ProductId.parse("a.dot").getOrThrow())

        storage.write("k", ByteArray(0))

        assertNotNull("empty payload must read back as empty, not null", storage.read("k"))
        assertArrayEquals(ByteArray(0), storage.read("k"))
    }

    /** `EncryptionUtil` returns "" instead of throwing when encryption fails. */
    @Test
    fun `a silently failed write is reported`() = runTest {
        val storage = EncryptedHostStorage(prefs.swallowingWrites(), ProductId.parse("a.dot").getOrThrow())

        val failure = runCatching { storage.write("k", byteArrayOf(9)) }.exceptionOrNull()

        assertTrue("expected HostLocalStorageReadException, got $failure", failure is HostLocalStorageReadException)
    }

    @Test
    fun `an undecryptable value reads as a miss, not empty bytes`() = runTest {
        val storage = EncryptedHostStorage(prefs, ProductId.parse("a.dot").getOrThrow())
        storage.write("k", byteArrayOf(9))
        prefs.corrupt()

        assertNull(storage.read("k"))
    }

    @Test
    fun `products cannot read each other's keys`() = runTest {
        EncryptedHostStorage(prefs, ProductId.parse("a.dot").getOrThrow()).write("shared", byteArrayOf(7))

        assertNull(EncryptedHostStorage(prefs, ProductId.parse("b.dot").getOrThrow()).read("shared"))
    }

    /** The core addresses a granted foreign read with the owner's key. */
    @Test
    fun `a foreign read reaches the owner's storage`() = runTest {
        val key = "truapi:product-storage:v2:13:counter.paseo:anonymous:count"
        EncryptedHostStorage(prefs, ProductId.parse("counter.paseo").getOrThrow()).write(key, byteArrayOf(7))

        assertArrayEquals(byteArrayOf(7), EncryptedHostStorage(prefs, ProductId.parse("oracle.paseo").getOrThrow()).read(key))
    }

    /** Only reads follow the owner in the key, so another product's store can never be written or cleared. */
    @Test
    fun `writes and clears stay in the caller's namespace`() = runTest {
        val key = "truapi:product-storage:v2:13:counter.paseo:anonymous:count"
        val owner = EncryptedHostStorage(prefs, ProductId.parse("counter.paseo").getOrThrow())
        val other = EncryptedHostStorage(prefs, ProductId.parse("oracle.paseo").getOrThrow())
        owner.write(key, byteArrayOf(1))

        other.write(key, byteArrayOf(2))
        other.clear(key)

        assertArrayEquals(byteArrayOf(1), owner.read(key))
    }

    @Test
    fun `own keys keep their physical key`() = runTest {
        val key = "truapi:product-storage:v2:13:counter.paseo:anonymous:count"
        EncryptedHostStorage(prefs, ProductId.parse("counter.paseo").getOrThrow()).write(key, byteArrayOf(1))

        assertNotNull(prefs.getDecryptedString("truapi/product/counter.paseo/$key"))
    }

    /**
     * The core lists a product's unscoped keys to move or clear their values, so a listing holds only the
     * caller's own keys.
     */
    @Test
    fun `keys list only the caller's keys under the prefix`() = runTest {
        val prefix = "truapi:product-storage:v1:13:counter.paseo:"
        val storage = EncryptedHostStorage(prefs, ProductId.parse("counter.paseo").getOrThrow())
        storage.write("${prefix}count", byteArrayOf(1))
        storage.write("truapi:product-storage:v2:13:counter.paseo:anonymous:count", byteArrayOf(2))
        EncryptedHostStorage(prefs, ProductId.parse("oracle.paseo").getOrThrow()).write("${prefix}total", byteArrayOf(3))

        assertEquals(listOf("${prefix}count"), storage.keys(prefix))
    }

    @Test
    fun `override storage cannot access an async runtime slot with the same key`() = runTest {
        val runtime = EncryptedHostCoreStorage(prefs)
        val overrides = EncryptedRemoteConfigStorage { prefs }
        val key = byteArrayOf(0x15, -1)

        runtime.write(key, byteArrayOf(42, -1))
        assertNull(overrides.read(key))
        overrides.write(key, ByteArray(0))
        assertArrayEquals(ByteArray(0), overrides.read(key))
        assertArrayEquals(byteArrayOf(42, -1), runtime.read(key))
        assertArrayEquals(key, runtime.keys().single())
        overrides.clear(key)
        assertNull(overrides.read(key))
        assertArrayEquals(byteArrayOf(42, -1), runtime.read(key))
    }

    @Test
    fun `runtime key enumeration excludes overrides stored without a runtime slot`() = runTest {
        EncryptedRemoteConfigStorage { prefs }.write(byteArrayOf(1), byteArrayOf(42))

        assertTrue(EncryptedHostCoreStorage(prefs).keys().isEmpty())
    }

    @Test
    fun `an unreadable override map is not mistaken for an empty map`() {
        val overrides = EncryptedRemoteConfigStorage { prefs }
        val key = byteArrayOf(1)
        overrides.write(key, byteArrayOf(1))
        prefs.corrupt()

        assertThrows(HostRejection::class.java) { overrides.read(key) }
    }

    @Test
    fun `a missing override slot needs no decryption`() {
        val storage = mockk<EncryptedPreferences> {
            every { hasKey(any()) } returns false
            every { getDecryptedString(any()) } throws IllegalStateException("decryption unavailable")
        }

        assertNull(EncryptedRemoteConfigStorage { storage }.read(byteArrayOf(1)))
    }

    @Test
    fun `runtime storage propagates cancellation while a synchronous read reports a host rejection`() = runTest {
        val cancelled = CancellationException()
        val storage = mockk<EncryptedPreferences> {
            every { hasKey(any()) } returns true
            every { getDecryptedString(any()) } throws cancelled
        }
        val runtime = EncryptedHostCoreStorage(storage)
        val overrides = EncryptedRemoteConfigStorage { storage }
        val key = byteArrayOf(1)

        assertSame(cancelled, runCatching { runtime.read(key) }.exceptionOrNull())
        assertThrows(HostRejection::class.java) { overrides.read(key) }
    }

    @Test
    fun `runtime and overrides each reject writes and clears that do not commit`() = runTest {
        val storage = prefs.failingCommits()
        val runtime = EncryptedHostCoreStorage(storage)
        val overrides = EncryptedRemoteConfigStorage { storage }
        val key = byteArrayOf(1)

        assertTrue(runCatching { runtime.write(key, byteArrayOf(1)) }.exceptionOrNull() is HostRejection)
        assertTrue(runCatching { runtime.clear(key) }.exceptionOrNull() is HostRejection)
        assertThrows(HostRejection::class.java) { overrides.write(key, byteArrayOf(1)) }
        assertThrows(HostRejection::class.java) { overrides.clear(key) }
    }

    @Test
    fun `a runtime write must still detect a swallowed encryption failure`() = runTest {
        val runtime = EncryptedHostCoreStorage(prefs.swallowingWrites())

        val failure = runCatching { runtime.write(byteArrayOf(1), byteArrayOf(42)) }.exceptionOrNull()

        assertTrue(failure is HostRejection)
    }

    @Test
    fun `core storage is shared across products by design`() = runTest {
        val first = EncryptedHostCoreStorage(prefs)
        val second = EncryptedHostCoreStorage(prefs)
        first.write(byteArrayOf(1), byteArrayOf(42))

        assertEquals(first.storageIdentifier, second.storageIdentifier)
        assertArrayEquals(byteArrayOf(42), second.read(byteArrayOf(1)))
        assertArrayEquals(byteArrayOf(1), second.keys().single())
    }

    /** The core asks the user again when a decision is missing, and cannot when reading it fails. */
    @Test
    fun `a permission that no longer decrypts reads as never decided`() = runTest {
        val storage = EncryptedHostCoreStorage(prefs)
        storage.write(CAMERA_PERMISSION_KEY, byteArrayOf(1))
        prefs.corrupt()

        assertNull(storage.read(CAMERA_PERMISSION_KEY))
    }

    /** A miss would make the core replace the key, and devices that know the old one could no longer reach this one. */
    @Test
    fun `a device key that no longer decrypts is an error`() = runTest {
        val storage = EncryptedHostCoreStorage(prefs)
        storage.write(DEVICE_ENCRYPTION_KEY, byteArrayOf(1))
        prefs.corrupt()

        val failure = runCatching { storage.read(DEVICE_ENCRYPTION_KEY) }.exceptionOrNull()

        assertTrue("expected HostRejection, got $failure", failure is HostRejection)
    }

    /** Secrets must not collide with, or be cleared as, a core storage slot of the same key. */
    @Test
    fun `encrypted values stay apart from core storage`() = runTest {
        val core = EncryptedHostCoreStorage(prefs)
        val encrypted = EncryptedHostValues(prefs)

        core.write(byteArrayOf(1), byteArrayOf(10))
        encrypted.write(byteArrayOf(1), byteArrayOf(20))
        core.clear(byteArrayOf(1))

        assertArrayEquals(byteArrayOf(20), encrypted.read(byteArrayOf(1)))
    }

    /** An absent secret and an unreadable one must not look alike to the core. */
    @Test
    fun `an encrypted value that never was stored is a miss, an undecryptable one an error`() = runTest {
        val encrypted = EncryptedHostValues(prefs)
        encrypted.write(byteArrayOf(1), byteArrayOf(20))
        prefs.corrupt()

        assertNull(encrypted.read(byteArrayOf(2)))
        val failure = runCatching { encrypted.read(byteArrayOf(1)) }.exceptionOrNull()
        assertTrue(failure is HostRejection)
    }

    /** The core records what a secret belongs to right after the write, so a secret still in memory could be lost with it. */
    @Test
    fun `an encrypted value not written to disk is reported`() = runTest {
        val encrypted = EncryptedHostValues(prefs.failingCommits())

        val failure = runCatching { encrypted.write(byteArrayOf(1), byteArrayOf(20)) }.exceptionOrNull()

        assertTrue("expected HostRejection, got $failure", failure is HostRejection)
    }

    @Test
    fun `a deleted encrypted value is a miss, and deleting none succeeds`() = runTest {
        val encrypted = EncryptedHostValues(prefs)
        encrypted.write(byteArrayOf(1), byteArrayOf(20))
        encrypted.write(byteArrayOf(2), byteArrayOf(30))

        encrypted.delete(byteArrayOf(1))
        encrypted.delete(byteArrayOf(3))

        assertNull(encrypted.read(byteArrayOf(1)))
        assertArrayEquals(byteArrayOf(30), encrypted.read(byteArrayOf(2)))
    }

    private companion object {
        // SCALE `CoreStorageKey::PermissionAuthorization` for the camera of `a.dot`, whose compact length is 5 times 4.
        val CAMERA_PERMISSION_KEY = byteArrayOf(2, 20) + "a.dot".encodeToByteArray() + byteArrayOf(0, 1)

        // SCALE `CoreStorageKey::DeviceEncryptionKey`.
        val DEVICE_ENCRYPTION_KEY = byteArrayOf(9)
    }
}

private class FakeEncryptedPreferences(
    private val dropWrites: Boolean = false,
    private val failCommits: Boolean = false,
) : EncryptedPreferences {
    private val values = mutableMapOf<String, String>()
    override val storageIdentifier = "test-encrypted-${java.util.UUID.randomUUID()}"

    override fun putEncryptedStringCommitted(field: String, value: String) {
        check(putEncryptedStringNow(field, value)) { "Commit failed" }
    }

    override fun removeKeyCommitted(field: String) {
        check(putEncryptedStringNow(field, null)) { "Commit failed" }
    }

    /** Mirrors EncryptionUtil storing "" when it cannot encrypt. */
    fun swallowingWrites() = FakeEncryptedPreferences(dropWrites = true)

    fun failingCommits() = FakeEncryptedPreferences(failCommits = true)

    fun corrupt() = values.keys.forEach { values[it] = "" }

    override fun putEncryptedString(field: String, value: String) {
        values[field] = if (dropWrites) "" else value
    }

    override fun putEncryptedStringNow(field: String, value: String?): Boolean {
        if (failCommits || (dropWrites && value != null)) return false
        if (value == null) removeKey(field) else putEncryptedString(field, value)
        return true
    }

    override fun getDecryptedString(field: String): String? = values[field]

    override fun hasKey(field: String): Boolean = values.containsKey(field)

    override fun keysStartingWith(prefix: String): List<String> = values.keys.filter { it.startsWith(prefix) }

    override fun removeKey(field: String) {
        values.remove(field)
    }

    override fun decryptedStringFlow(field: String): Flow<String?> = flowOf(values[field])
}
