package io.paritytech.polkadotapp.feature_backup_impl.presentation.writeDownPhrase

import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.mockk.verify
import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.novasama.substrate_sdk_android.encrypt.mnemonic.MnemonicCreator
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.ConfirmMnemonicPayload
import io.paritytech.polkadotapp.feature_backup_impl.BackupRouter
import io.paritytech.polkadotapp.feature_backup_impl.domain.writeDownPhrase.WriteDownPhraseInteractor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

class WriteDownPhraseViewModelTest {
    private val mnemonic: Mnemonic = MnemonicCreator.randomMnemonic(Mnemonic.Length.TWELVE)
    private val router = mockk<BackupRouter>(relaxed = true)
    private val interactor = mockk<WriteDownPhraseInteractor> {
        every { generatePhrase() } returns mnemonic
    }

    @Before
    fun setUp() {
        Dispatchers.setMain(StandardTestDispatcher())
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `shows the generated phrase in order`() {
        val viewModel = WriteDownPhraseViewModel(interactor, router)

        assertEquals(mnemonic.wordList, viewModel.words.map { it.value })
    }

    @Test
    fun `written down opens the confirmation that creates the wallet from the shown phrase`() {
        val payload = slot<ConfirmMnemonicPayload>()
        val viewModel = WriteDownPhraseViewModel(interactor, router)

        viewModel.onWrittenDown()

        verify { router.openConfirmMnemonic(capture(payload)) }
        assertEquals(ConfirmMnemonicPayload.Purpose.CREATE_WALLET, payload.captured.purpose)
        assertArrayEquals(mnemonic.entropy, payload.captured.mnemonic.entropy)
    }

    @Test
    fun `back closes the screen without a wallet`() {
        val viewModel = WriteDownPhraseViewModel(interactor, router)

        viewModel.onBackClick()

        verify { router.back() }
        verify(exactly = 0) { router.returnCreatedWallet() }
    }
}
