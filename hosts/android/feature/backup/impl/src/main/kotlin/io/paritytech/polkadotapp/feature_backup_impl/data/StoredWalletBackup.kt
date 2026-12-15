package io.paritytech.polkadotapp.feature_backup_impl.data

import io.paritytech.polkadotapp.feature_backup_impl.domain.PasskeyCheck
import io.paritytech.polkadotapp.feature_backup_impl.domain.WalletBackup
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlin.time.Instant

@Serializable
internal sealed interface StoredWalletBackup {
    @Serializable
    @SerialName("passkey")
    class Passkey(val id: String) : StoredWalletBackup

    @Serializable
    @SerialName("generated_phrase")
    data object GeneratedPhrase : StoredWalletBackup

    @Serializable
    @SerialName("imported_phrase")
    data object ImportedPhrase : StoredWalletBackup
}

@Serializable
internal class StoredPasskeyCheck(val exists: Boolean, val checkedAtMillis: Long)

internal fun WalletBackup.toStored(): StoredWalletBackup = when (this) {
    is WalletBackup.Passkey -> StoredWalletBackup.Passkey(id.base64Url)
    WalletBackup.GeneratedPhrase -> StoredWalletBackup.GeneratedPhrase
    WalletBackup.ImportedPhrase -> StoredWalletBackup.ImportedPhrase
}

internal fun PasskeyCheck.toStored(): StoredPasskeyCheck {
    return StoredPasskeyCheck(exists, checkedAt.toEpochMilliseconds())
}

internal fun mergeWalletBackup(
    backupType: StoredWalletBackup,
    check: StoredPasskeyCheck?,
    isPhraseConfirmed: Boolean,
): Result<WalletBackup> = when (backupType) {
    is StoredWalletBackup.Passkey -> passkeyBackup(backupType, check, isPhraseConfirmed)
    StoredWalletBackup.GeneratedPhrase -> Result.success(WalletBackup.GeneratedPhrase)
    StoredWalletBackup.ImportedPhrase -> Result.success(WalletBackup.ImportedPhrase)
}

private fun passkeyBackup(
    backupType: StoredWalletBackup.Passkey,
    check: StoredPasskeyCheck?,
    isPhraseConfirmed: Boolean,
): Result<WalletBackup> {
    if (check == null) return Result.failure(missingCheckError(backupType))

    val lastCheck = PasskeyCheck(check.exists, Instant.fromEpochMilliseconds(check.checkedAtMillis))
    val backup = WalletBackup.Passkey(PasskeyId(backupType.id), lastCheck, isPhraseConfirmed)

    return Result.success(backup)
}

private fun missingCheckError(backupType: StoredWalletBackup.Passkey): IllegalStateException {
    return IllegalStateException("Expected a stored check for passkey ${backupType.id}, found none")
}
