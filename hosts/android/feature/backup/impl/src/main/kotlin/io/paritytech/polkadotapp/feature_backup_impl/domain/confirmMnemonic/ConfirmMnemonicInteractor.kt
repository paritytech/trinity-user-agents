package io.paritytech.polkadotapp.feature_backup_impl.domain.confirmMnemonic

import io.paritytech.polkadotapp.feature_backup_impl.data.WalletBackupStore
import io.paritytech.polkadotapp.feature_backup_impl.domain.InitWalletUseCase
import io.paritytech.polkadotapp.feature_backup_impl.domain.NewWallet
import javax.inject.Inject

class ConfirmMnemonicInteractor @Inject constructor(
    private val initWallet: InitWalletUseCase,
    private val walletBackupStore: WalletBackupStore,
) {
    suspend fun createWallet(entropy: ByteArray): Result<Unit> = initWallet(NewWallet.FromGeneratedPhrase(entropy))

    suspend fun confirmPhraseWrittenDown(): Result<Unit> = walletBackupStore.confirmPhraseWrittenDown()
}
