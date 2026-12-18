package io.paritytech.polkadotapp.feature_backup_impl.data

import io.paritytech.polkadotapp.common.data.storage.SingleValueStorage
import io.paritytech.polkadotapp.common.data.storage.SingleValueStorageFactory
import io.paritytech.polkadotapp.common.data.storage.preferences.store.PreferencesSingleValueSerializer
import io.paritytech.polkadotapp.common.utils.flatten
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_backup_impl.domain.PasskeyCheck
import io.paritytech.polkadotapp.feature_backup_impl.domain.WalletBackup
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.serialization.json.Json
import javax.inject.Inject
import javax.inject.Singleton

private const val WALLET_BACKUP_KEY = "wallet_backup"
private const val PASSKEY_CHECK_KEY = "wallet_passkey_check"
private const val PHRASE_CONFIRMED_KEY = "wallet_phrase_confirmed"

@Singleton
class WalletBackupStore @Inject constructor(
    storageFactory: SingleValueStorageFactory,
    json: Json,
) {
    // A wallet made before backups were recorded has no record, so it reads as an imported phrase.
    private val backupTypeStorage: SingleValueStorage<StoredWalletBackup> = storageFactory.preferences(
        key = WALLET_BACKUP_KEY,
        default = StoredWalletBackup.ImportedPhrase,
        serializer = PreferencesSingleValueSerializer.json(json, StoredWalletBackup.serializer()),
    )
    private val checkStorage: SingleValueStorage<StoredPasskeyCheck> = storageFactory.preferences(
        key = PASSKEY_CHECK_KEY,
        default = null,
        serializer = PreferencesSingleValueSerializer.json(json, StoredPasskeyCheck.serializer()),
    )
    private val phraseConfirmedStorage: SingleValueStorage<Boolean> = storageFactory.preferences(
        key = PHRASE_CONFIRMED_KEY,
        default = false,
        serializer = PreferencesSingleValueSerializer.boolean(),
    )

    // Both storages have a default, so they never emit null.
    fun observe(): Flow<Result<WalletBackup>> {
        return combine(
            backupTypeStorage.valueFlow().filterNotNull(),
            checkStorage.valueFlow(),
            phraseConfirmedStorage.valueFlow().filterNotNull(),
            ::mergeWalletBackup,
        ).catch { error -> emit(Result.failure(error)) }
    }

    suspend fun read(): Result<WalletBackup> {
        return runCancellableCatching { readStored() }.flatten()
    }

    // The backup type goes last, so a new wallet is never read with the previous wallet's check or confirmation.
    suspend fun save(backup: WalletBackup): Result<Unit> = runCancellableCatching {
        saveWalletFields(backup)
        backupTypeStorage.saveValue(backup.toStored())
    }

    suspend fun recordPasskeyCheck(check: PasskeyCheck): Result<Unit> {
        return runCancellableCatching { checkStorage.saveValue(check.toStored()) }
    }

    suspend fun confirmPhraseWrittenDown(): Result<Unit> {
        return runCancellableCatching { phraseConfirmedStorage.saveValue(true) }
    }

    private suspend fun readStored(): Result<WalletBackup> {
        val backupType = backupTypeStorage.requireValue()
        val check = checkStorage.getValue()
        val isPhraseConfirmed = phraseConfirmedStorage.requireValue()

        return mergeWalletBackup(backupType, check, isPhraseConfirmed)
    }

    private suspend fun saveWalletFields(backup: WalletBackup) {
        if (backup !is WalletBackup.Passkey) {
            checkStorage.removeValue()
            phraseConfirmedStorage.removeValue()
            return
        }

        checkStorage.saveValue(backup.lastCheck.toStored())
        phraseConfirmedStorage.saveValue(backup.isPhraseConfirmed)
    }
}
