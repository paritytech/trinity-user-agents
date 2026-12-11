package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapResult
import io.paritytech.polkadotapp.feature_backup_api.domain.ExistingPasskeyVerificationMethod
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatusService
import io.paritytech.polkadotapp.feature_backup_impl.data.WalletBackupStore
import io.paritytech.polkadotapp.tools_backup_api.domain.WalletPasskeysService
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyExistenceCheck
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

class RealWalletBackupStatusService @Inject constructor(
    private val walletBackupStore: WalletBackupStore,
    private val walletPasskeysService: WalletPasskeysService,
    private val recordPasskeyPresence: RecordPasskeyPresenceUseCase,
) : WalletBackupStatusService {
    override fun observeStatus(): Flow<Result<WalletBackupStatus>> {
        return walletBackupStore.observe().mapResult { it.toStatus() }
    }

    override fun observeIsFirstTimePhraseConfirmationRelevant(): Flow<Result<Boolean>> {
        return walletBackupStore.observe().mapResult { it is WalletBackup.Passkey && !it.isPhraseConfirmed }
    }

    override suspend fun confirmPhraseWrittenDown(): Result<Unit> = walletBackupStore.confirmPhraseWrittenDown()

    override suspend fun passkeyVerificationMethod(): ExistingPasskeyVerificationMethod {
        val backup = walletBackupStore.read()
            .logFailure("Unreadable wallet backup record, hiding the passkey check")
            .getOrNull()
        if (backup !is WalletBackup.Passkey) return ExistingPasskeyVerificationMethod.NotApplicable

        return when (walletPasskeysService.passkeyExistenceCheck()) {
            PasskeyExistenceCheck.SILENT -> ExistingPasskeyVerificationMethod.Silent
            PasskeyExistenceCheck.CONFIRMATION_REQUIRED -> ExistingPasskeyVerificationMethod.ConfirmationRequired
        }
    }

    override suspend fun checkPasskey(): Result<Boolean> {
        return walletBackupStore.read()
            .flatMap(::requirePasskey)
            .flatMap { passkey -> walletPasskeysService.checkPasskeyExists(passkey.id) }
            .flatMap { exists -> recordPasskeyPresence(exists).map { exists } }
    }
}

fun WalletBackup.toStatus(): WalletBackupStatus = when (this) {
    is WalletBackup.Passkey -> passkeyStatus()
    WalletBackup.GeneratedPhrase -> WalletBackupStatus.BackedUpWithPhrase
    WalletBackup.ImportedPhrase -> WalletBackupStatus.ImportedPhrase
}

private fun WalletBackup.Passkey.passkeyStatus(): WalletBackupStatus = when {
    lastCheck.exists -> WalletBackupStatus.BackedUpWithPasskey(lastCheck.checkedAt)
    isPhraseConfirmed -> WalletBackupStatus.BackedUpWithPhrase
    else -> WalletBackupStatus.PasskeyMissing
}

private fun requirePasskey(backup: WalletBackup): Result<WalletBackup.Passkey> {
    if (backup is WalletBackup.Passkey) return Result.success(backup)

    val error = IllegalStateException("Checking a passkey needs a passkey wallet, the wallet is backed up as $backup")
    return Result.failure(error)
}
