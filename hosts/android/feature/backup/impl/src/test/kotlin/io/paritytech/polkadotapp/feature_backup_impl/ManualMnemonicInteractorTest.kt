package io.paritytech.polkadotapp.feature_backup_impl

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.novasama.substrate_sdk_android.encrypt.mnemonic.MnemonicCreator
import io.paritytech.polkadotapp.feature_backup_impl.domain.InitWalletUseCase
import io.paritytech.polkadotapp.feature_backup_impl.domain.NewWallet
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertTrue
import org.junit.Test

class ManualMnemonicInteractorTest {
    private val initWallet = mockk<InitWalletUseCase>()
    private val interactor = RealManualMnemonicInteractor(initWallet)

    @Test
    fun `an entered phrase is recorded as imported`() = runTest {
        val mnemonic = MnemonicCreator.randomMnemonic(Mnemonic.Length.TWELVE)
        coEvery { initWallet(any()) } returns Result.success(Unit)

        interactor.restoreAccountWithEnteredMnemonic(mnemonic.words)

        coVerify {
            initWallet(match { it is NewWallet.FromImportedPhrase && it.entropy.contentEquals(mnemonic.entropy) })
        }
    }

    @Test
    fun `an invalid phrase writes no wallet`() = runTest {
        val result = interactor.restoreAccountWithEnteredMnemonic("not a valid phrase")

        assertTrue("Expected failure, got $result", result.isFailure)
        coVerify(exactly = 0) { initWallet(any()) }
    }
}
