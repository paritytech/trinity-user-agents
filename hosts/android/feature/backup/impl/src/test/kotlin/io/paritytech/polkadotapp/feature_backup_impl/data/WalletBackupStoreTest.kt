package io.paritytech.polkadotapp.feature_backup_impl.data

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.storage.SingleValueStorageFactory
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.common.di.modules.NetworkModule
import io.paritytech.polkadotapp.feature_backup_impl.domain.PasskeyCheck
import io.paritytech.polkadotapp.feature_backup_impl.domain.WalletBackup
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Instant

private const val WALLET_BACKUP_KEY = "wallet_backup"

class WalletBackupStoreTest {
    private val passkeyId = PasskeyId("passkey-id")
    private val createdCheck = PasskeyCheck(exists = true, checkedAt = Instant.fromEpochMilliseconds(1_000L))
    private val laterCheck = PasskeyCheck(exists = false, checkedAt = Instant.fromEpochMilliseconds(2_000L))

    private val storedValues = MutableStateFlow<Map<String, String>>(emptyMap())
    private val preferences = mockk<Preferences> {
        every { getString(any()) } answers { storedValues.value[firstArg()] }
        every { putString(any(), any()) } answers { putStored(firstArg(), secondArg()) }
        every { removeField(any()) } answers { putStored(firstArg(), null) }
        every { keyFlow(any()) } answers { storedValues.map { firstArg() } }
    }
    private val store = WalletBackupStore(SingleValueStorageFactory(preferences), NetworkModule().provideJson())

    @Test
    fun `a missing record reads as an imported phrase`() = runTest {
        assertEquals(WalletBackup.ImportedPhrase, store.read().getOrThrow())
        assertEquals(WalletBackup.ImportedPhrase, store.observe().first().getOrThrow())
    }

    @Test
    fun `an unparseable record fails to observe and to read`() = runTest {
        putStored(WALLET_BACKUP_KEY, "not a wallet backup")

        assertReadAndObserveFail()
    }

    @Test
    fun `every record reads back as saved`() = runTest {
        val records = listOf(unconfirmedPasskey(), WalletBackup.GeneratedPhrase, WalletBackup.ImportedPhrase)

        val readBack = records.map { record -> saveAndRead(record) }

        assertEquals(records, readBack)
    }

    @Test
    fun `a recorded check replaces the passkey's last check`() = runTest {
        store.save(unconfirmedPasskey()).getOrThrow()

        store.recordPasskeyCheck(laterCheck).getOrThrow()

        assertEquals(unconfirmedPasskey().copy(lastCheck = laterCheck), store.read().getOrThrow())
    }

    @Test
    fun `confirming the phrase marks the passkey wallet confirmed`() = runTest {
        store.save(unconfirmedPasskey()).getOrThrow()

        store.confirmPhraseWrittenDown().getOrThrow()

        assertEquals(unconfirmedPasskey().copy(isPhraseConfirmed = true), store.read().getOrThrow())
    }

    @Test
    fun `a check and a confirmation are both kept`() = runTest {
        store.save(unconfirmedPasskey()).getOrThrow()

        store.recordPasskeyCheck(laterCheck).getOrThrow()
        store.confirmPhraseWrittenDown().getOrThrow()

        val expected = WalletBackup.Passkey(passkeyId, laterCheck, isPhraseConfirmed = true)
        assertEquals(expected, store.read().getOrThrow())
    }

    @Test
    fun `a new passkey wallet starts unconfirmed with its own check`() = runTest {
        store.save(unconfirmedPasskey()).getOrThrow()
        store.confirmPhraseWrittenDown().getOrThrow()
        val newPasskey = WalletBackup.Passkey(PasskeyId("new-passkey-id"), laterCheck, isPhraseConfirmed = false)

        store.save(newPasskey).getOrThrow()

        assertEquals(newPasskey, store.read().getOrThrow())
    }

    @Test
    fun `a phrase wallet keeps no passkey check or confirmation`() = runTest {
        store.save(unconfirmedPasskey()).getOrThrow()
        store.confirmPhraseWrittenDown().getOrThrow()

        store.save(WalletBackup.GeneratedPhrase).getOrThrow()

        assertEquals(setOf(WALLET_BACKUP_KEY), storedValues.value.keys)
    }

    @Test
    fun `a check and a confirmation leave a phrase wallet as it is`() = runTest {
        store.save(WalletBackup.GeneratedPhrase).getOrThrow()

        store.recordPasskeyCheck(laterCheck).getOrThrow()
        store.confirmPhraseWrittenDown().getOrThrow()

        assertEquals(WalletBackup.GeneratedPhrase, store.read().getOrThrow())
    }

    @Test
    fun `a passkey record without a check fails to observe and to read`() = runTest {
        putStored(WALLET_BACKUP_KEY, """{"type":"passkey","id":"passkey-id"}""")

        assertReadAndObserveFail()
    }

    @Test
    fun `the observed wallet follows a recorded check`() = runTest {
        store.save(unconfirmedPasskey()).getOrThrow()

        store.recordPasskeyCheck(laterCheck).getOrThrow()

        assertEquals(unconfirmedPasskey().copy(lastCheck = laterCheck), store.observe().first().getOrThrow())
    }

    private suspend fun assertReadAndObserveFail() {
        val read = store.read()
        val observed = store.observe().first()

        assertTrue("Expected a read failure, got $read", read.isFailure)
        assertTrue("Expected an observed failure, got $observed", observed.isFailure)
    }

    private suspend fun saveAndRead(record: WalletBackup): WalletBackup {
        store.save(record).getOrThrow()

        return store.read().getOrThrow()
    }

    private fun unconfirmedPasskey(): WalletBackup.Passkey {
        return WalletBackup.Passkey(passkeyId, createdCheck, isPhraseConfirmed = false)
    }

    private fun putStored(key: String, value: String?) {
        storedValues.update { values -> if (value == null) values - key else values + (key to value) }
    }
}
