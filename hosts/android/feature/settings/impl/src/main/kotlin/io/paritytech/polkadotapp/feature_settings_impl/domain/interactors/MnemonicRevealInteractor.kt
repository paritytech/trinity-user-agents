package io.paritytech.polkadotapp.feature_settings_impl.domain.interactors

import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.AccountSecretsStorage
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.requireMetaAccountPassphrase
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatusService
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

interface MnemonicRevealInteractor {
    suspend fun getMnemonic(): Mnemonic

    fun observeIsFirstTimePhraseConfirmationRelevant(): Flow<Result<Boolean>>
}

class RealMnemonicRevealInteractor @Inject constructor(
    private val accountRepository: AccountRepository,
    private val accountSecretsStorage: AccountSecretsStorage,
    private val walletBackupStatusService: WalletBackupStatusService,
) : MnemonicRevealInteractor {
    override suspend fun getMnemonic(): Mnemonic {
        val account = accountRepository.getWalletAccount()
        return accountSecretsStorage.requireMetaAccountPassphrase(account.id)
    }

    override fun observeIsFirstTimePhraseConfirmationRelevant(): Flow<Result<Boolean>> =
        walletBackupStatusService.observeIsFirstTimePhraseConfirmationRelevant()
}
