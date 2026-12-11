package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_backup_impl.data.WalletBackupStore
import io.paritytech.polkadotapp.tools_backup_api.domain.PasskeyWallet
import javax.inject.Inject
import kotlin.time.Instant

sealed interface NewWallet {
    val entropy: ByteArray

    class FromPasskey(val wallet: PasskeyWallet) : NewWallet {
        override val entropy: ByteArray get() = wallet.entropy
    }

    class FromGeneratedPhrase(override val entropy: ByteArray) : NewWallet

    class FromImportedPhrase(override val entropy: ByteArray) : NewWallet
}

class InitWalletUseCase @Inject constructor(
    private val accountRepository: AccountRepository,
    private val walletBackupStore: WalletBackupStore,
    private val timeProvider: TimeProvider,
) {
    // The record goes first: accounts without it would read as an imported phrase and never warn.
    suspend operator fun invoke(wallet: NewWallet): Result<Unit> {
        val now = timeProvider.now()
        val backup = wallet.toWalletBackup(now)

        return requireNoWallet(wallet)
            .flatMap { walletBackupStore.save(backup) }
            .flatMap { initAccounts(wallet.entropy) }
    }

    // A second wallet would be stored beside the active one while its record replaced the active wallet's record.
    private suspend fun requireNoWallet(newWallet: NewWallet): Result<Unit> {
        val walletExists = runCancellableCatching { accountRepository.areAccountsInitialized() }

        return walletExists.flatMap { exists ->
            if (exists) Result.failure(WalletAlreadyExistsException(newWallet)) else Result.success(Unit)
        }
    }

    private suspend fun initAccounts(entropy: ByteArray): Result<Unit> {
        return runCancellableCatching { accountRepository.initAccounts(entropy) }
    }
}

private fun NewWallet.toWalletBackup(now: Instant): WalletBackup = when (this) {
    is NewWallet.FromPasskey -> WalletBackup.Passkey(
        id = wallet.passkeyId,
        lastCheck = PasskeyCheck(exists = true, checkedAt = now),
        isPhraseConfirmed = false,
    )
    is NewWallet.FromGeneratedPhrase -> WalletBackup.GeneratedPhrase
    is NewWallet.FromImportedPhrase -> WalletBackup.ImportedPhrase
}
