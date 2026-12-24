package io.paritytech.polkadotapp.feature_backup_impl

import io.novasama.substrate_sdk_android.encrypt.mnemonic.MnemonicCreator
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_backup_impl.domain.InitWalletUseCase
import io.paritytech.polkadotapp.feature_backup_impl.domain.NewWallet
import javax.inject.Inject

interface ManualMnemonicInteractor {
    suspend fun restoreAccountWithEnteredMnemonic(words: String): Result<Unit>
}

class RealManualMnemonicInteractor @Inject constructor(
    private val initWallet: InitWalletUseCase,
) : ManualMnemonicInteractor {
    override suspend fun restoreAccountWithEnteredMnemonic(words: String): Result<Unit> {
        return runCancellableCatching { MnemonicCreator.fromWords(words).entropy }
            .flatMap { initWallet(NewWallet.FromImportedPhrase(it)) }
    }
}
