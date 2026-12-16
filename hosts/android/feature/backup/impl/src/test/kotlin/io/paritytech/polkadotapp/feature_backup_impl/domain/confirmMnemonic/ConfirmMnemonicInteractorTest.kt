package io.paritytech.polkadotapp.feature_backup_impl.domain.confirmMnemonic

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.novasama.substrate_sdk_android.encrypt.mnemonic.MnemonicCreator
import io.paritytech.polkadotapp.feature_backup_impl.data.WalletBackupStore
import io.paritytech.polkadotapp.feature_backup_impl.domain.InitWalletUseCase
import io.paritytech.polkadotapp.feature_backup_impl.domain.NewWallet
import kotlinx.coroutines.test.runTest
import org.junit.Test

class ConfirmMnemonicInteractorTest {
    private val initWallet = mockk<InitWalletUseCase>()
    private val walletBackupStore = mockk<WalletBackupStore>()
    private val interactor = ConfirmMnemonicInteractor(initWallet, walletBackupStore)

    @Test
    fun `a confirmed new phrase is recorded as a generated phrase`() = runTest {
        val mnemonic = MnemonicCreator.randomMnemonic(Mnemonic.Length.TWELVE)
        coEvery { initWallet(any()) } returns Result.success(Unit)

        interactor.createWallet(mnemonic.entropy)

        coVerify {
            initWallet(match { it is NewWallet.FromGeneratedPhrase && it.entropy.contentEquals(mnemonic.entropy) })
        }
    }

    @Test
    fun `a confirmed backup phrase is recorded as written down`() = runTest {
        coEvery { walletBackupStore.confirmPhraseWrittenDown() } returns Result.success(Unit)

        interactor.confirmPhraseWrittenDown()

        coVerify(exactly = 1) { walletBackupStore.confirmPhraseWrittenDown() }
    }
}
