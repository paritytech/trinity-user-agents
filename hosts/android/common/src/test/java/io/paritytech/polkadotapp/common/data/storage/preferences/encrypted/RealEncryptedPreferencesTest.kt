package io.paritytech.polkadotapp.common.data.storage.preferences.encrypted

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import org.junit.Assert.assertFalse
import org.junit.Test

class RealEncryptedPreferencesTest {
    @Test
    fun `a failed disk commit restores the previous ciphertext in memory after either a write or a clear`() {
        val preferences = mockk<Preferences> {
            every { getString("key") } returns "saved"
            every { putStringNow("key", any()) } returns false
            every { putString("key", "saved") } returns Unit
        }
        val encryption = mockk<EncryptionUtil> { every { encrypt("value") } returns "encrypted" }
        val storage = RealEncryptedPreferences(preferences, encryption)

        assertFalse(storage.putEncryptedStringNow("key", "value"))
        assertFalse(storage.putEncryptedStringNow("key", null))

        verify(exactly = 1) { preferences.putStringNow("key", "encrypted") }
        verify(exactly = 1) { preferences.putStringNow("key", null) }
        verify(exactly = 2) { preferences.putString("key", "saved") }
    }

    @Test
    fun `a failed encryption cannot replace an existing value with empty ciphertext`() {
        val preferences = mockk<Preferences>()
        val encryption = mockk<EncryptionUtil> { every { encrypt("value") } returns "" }
        val storage = RealEncryptedPreferences(preferences, encryption)

        assertFalse(storage.putEncryptedStringNow("key", "value"))

        verify(exactly = 0) { preferences.putStringNow(any(), any()) }
    }
}
