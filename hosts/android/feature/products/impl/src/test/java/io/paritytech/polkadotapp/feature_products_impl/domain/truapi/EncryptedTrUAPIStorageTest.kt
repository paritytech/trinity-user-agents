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
    fun `both settings callers read the same tagged bytes and clear the same slot`() = runTest {
        val runtime = EncryptedHostSettingsStorage.forRuntime(prefs)
        val overrides = EncryptedHostSettingsStorage.forRemoteConfig { prefs }
        val key = byteArrayOf(0x15, -1)

        assertNull(overrides.read(key))
        runtime.write(key, byteArrayOf(42, -1))
        assertEquals("v1:2aff", prefs.getDecryptedString("truapi/core/15ff"))
        assertArrayEquals(byteArrayOf(42, -1), overrides.read(key))
        overrides.write(key, ByteArray(0))
        assertArrayEquals(ByteArray(0), runtime.read(key))
        overrides.clear(key)
        assertNull(runtime.read(key))
    }

    @Test
    fun `an unreadable slot is a runtime miss but cannot be mistaken for an empty override map`() = runTest {
        val runtime = EncryptedHostSettingsStorage.forRuntime(prefs)
        val overrides = EncryptedHostSettingsStorage.forRemoteConfig { prefs }
        val key = byteArrayOf(1)
        overrides.write(key, byteArrayOf(1))
        prefs.corrupt()

        assertNull(runtime.read(key))
        assertThrows(HostRejection::class.java) { overrides.read(key) }
    }

    @Test
    fun `a missing override slot needs no decryption`() {
        val storage = mockk<EncryptedPreferences> {
            every { hasKey(any()) } returns false
            every { getDecryptedString(any()) } throws IllegalStateException("decryption unavailable")
        }

        assertNull(EncryptedHostSettingsStorage.forRemoteConfig { storage }.read(byteArrayOf(1)))
    }

    @Test
    fun `the runtime bridge handles cancellation while a synchronous read reports a host rejection`() = runTest {
        val cancelled = CancellationException()
        val storage = mockk<EncryptedPreferences> {
            every { hasKey(any()) } returns true
            every { getDecryptedString(any()) } throws cancelled
        }
        val runtime = EncryptedHostSettingsStorage.forRuntime(storage)
        val overrides = EncryptedHostSettingsStorage.forRemoteConfig { storage }
        val key = byteArrayOf(1)

        assertSame(cancelled, runCatching { runtime.read(key) }.exceptionOrNull())
        assertThrows(HostRejection::class.java) { overrides.read(key) }
    }

    @Test
    fun `only overrides require a disk commit for writes and clears`() = runTest {
        val storage = prefs.failingCommits()
        val runtime = EncryptedHostSettingsStorage.forRuntime(storage)
        val overrides = EncryptedHostSettingsStorage.forRemoteConfig { storage }
        val key = byteArrayOf(1)

        runtime.write(key, byteArrayOf(1))
        runtime.clear(key)
        assertThrows(HostRejection::class.java) { overrides.write(key, byteArrayOf(1)) }
        assertThrows(HostRejection::class.java) { overrides.clear(key) }
    }

    @Test
    fun `a runtime write must still detect a swallowed encryption failure`() = runTest {
        val runtime = EncryptedHostSettingsStorage.forRuntime(prefs.swallowingWrites())

        val failure = runCatching { runtime.write(byteArrayOf(1), byteArrayOf(42)) }.exceptionOrNull()

        assertTrue(failure is HostRejection)
    }

    @Test
    fun `settings storage is shared across products by design`() = runTest {
        val first = EncryptedHostSettingsStorage.forRuntime(prefs)
        first.write(byteArrayOf(1), byteArrayOf(42))

        assertArrayEquals(byteArrayOf(42), EncryptedHostSettingsStorage.forRuntime(prefs).read(byteArrayOf(1)))
    }

    @Test
    fun `the device secret keeps its encrypted preference through restart and transfer`() = runTest {
        val key = byteArrayOf(9)
        prefs.putEncryptedString("truapi/core/09", "v1:" + "2a".repeat(32))
        val secrets = EncryptedHostValues(prefs)

        assertArrayEquals(ByteArray(32) { 42 }, secrets.read(key))
        secrets.write(key, ByteArray(32) { 7 })
        assertEquals("v1:" + "07".repeat(32), prefs.getDecryptedString("truapi/core/09"))
        assertArrayEquals(ByteArray(32) { 7 }, EncryptedHostValues(prefs).read(key))
        secrets.delete(key)
        assertNull(prefs.getDecryptedString("truapi/core/09"))
    }

    @Test
    fun `a damaged device key cannot be mistaken for a fresh installation`() = runTest {
        prefs.putEncryptedString("truapi/core/09", "")

        val failure = runCatching { EncryptedHostValues(prefs).read(byteArrayOf(9)) }.exceptionOrNull()

        assertTrue(failure is HostRejection)
    }

    @Test
    fun `an unreadable or malformed app key stops startup instead of creating a new identity`() {
        val storage = mockk<EncryptedPreferences> {
            every { hasKey("truapi/core/09") } returns false
            every { hasKey("our_device_private_key") } returns true
        }
        val handOver = TrUAPIDeviceKeyHandOver(storage)

        for (stored in listOf(null, "", "not hex", "2a".repeat(31), "2a".repeat(33))) {
            every { storage.getDecryptedString("our_device_private_key") } returns stored
            assertThrows(IllegalStateException::class.java) { handOver.keyToHandOver() }
        }
    }

    @Test
    fun `an older app key cannot overwrite a stored device key even if decryption fails`() {
        val handOver = TrUAPIDeviceKeyHandOver(prefs)
        assertNull(handOver.keyToHandOver())
        prefs.putEncryptedString("our_device_private_key", "2a".repeat(32))
        assertArrayEquals(ByteArray(32) { 42 }, handOver.keyToHandOver())

        prefs.putEncryptedString("truapi/core/09", "")

        assertNull(handOver.keyToHandOver())
        assertEquals("2a".repeat(32), prefs.getDecryptedString("our_device_private_key"))
    }

    @Test
    fun `settings cannot read or change the device secret`() {
        val settings = EncryptedHostSettingsStorage.forRuntime(prefs)
        val key = byteArrayOf(9)
        prefs.putEncryptedString("truapi/core/09", "v1:" + "2a".repeat(32))

        assertThrows(HostRejection::class.java) { settings.read(key) }
        assertThrows(HostRejection::class.java) { settings.write(key, byteArrayOf(1)) }
        assertThrows(HostRejection::class.java) { settings.clear(key) }
    }

    /** Secrets must not collide with, or be cleared as, a setting of the same key. */
    @Test
    fun `encrypted values stay apart from settings`() = runTest {
        val settings = EncryptedHostSettingsStorage.forRuntime(prefs)
        val encrypted = EncryptedHostValues(prefs)

        settings.write(byteArrayOf(1), byteArrayOf(10))
        encrypted.write(byteArrayOf(1), byteArrayOf(20))
        settings.clear(byteArrayOf(1))

        assertEquals("v1:14", prefs.getDecryptedString("truapi/encrypted/01"))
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
}

private class FakeEncryptedPreferences(
    private val dropWrites: Boolean = false,
    private val failCommits: Boolean = false,
) : EncryptedPreferences {
    private val values = mutableMapOf<String, String>()

    /** Mirrors EncryptionUtil storing "" when it cannot encrypt. */
    fun swallowingWrites() = FakeEncryptedPreferences(dropWrites = true)

    /** Keeps values in memory, as `apply()` does, but never reaches the disk. */
    fun failingCommits() = FakeEncryptedPreferences(failCommits = true)

    fun corrupt() = values.keys.forEach { values[it] = "" }

    override fun putEncryptedString(field: String, value: String) {
        values[field] = if (dropWrites) "" else value
    }

    override fun putEncryptedStringNow(field: String, value: String?): Boolean {
        if (value == null) removeKey(field) else putEncryptedString(field, value)
        return !failCommits
    }

    override fun getDecryptedString(field: String): String? = values[field]

    override fun hasKey(field: String): Boolean = values.containsKey(field)

    override fun keysStartingWith(prefix: String): List<String> = values.keys.filter { it.startsWith(prefix) }

    override fun removeKey(field: String) {
        values.remove(field)
    }

    override fun decryptedStringFlow(field: String): Flow<String?> = flowOf(values[field])
}
