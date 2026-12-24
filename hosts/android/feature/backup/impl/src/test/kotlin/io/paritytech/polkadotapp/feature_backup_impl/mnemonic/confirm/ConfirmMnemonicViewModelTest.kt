package io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm

import androidx.lifecycle.SavedStateHandle
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.mockk.verify
import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.novasama.substrate_sdk_android.encrypt.mnemonic.MnemonicCreator
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.ConfirmMnemonicPayload
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.parcel.toParcelable
import io.paritytech.polkadotapp.feature_backup_impl.BackupRouter
import io.paritytech.polkadotapp.feature_backup_impl.domain.confirmMnemonic.ConfirmMnemonicInteractor
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

class ConfirmMnemonicViewModelTest {
    private val mainDispatcher = StandardTestDispatcher()
    private val mnemonic: Mnemonic = MnemonicCreator.randomMnemonic(Mnemonic.Length.TWELVE)
    private val router = mockk<BackupRouter>(relaxed = true)
    private val interactor = mockk<ConfirmMnemonicInteractor> {
        coEvery { createWallet(any()) } returns Result.success(Unit)
        coEvery { confirmPhraseWrittenDown() } returns Result.success(Unit)
    }

    @Before
    fun setUp() {
        Dispatchers.setMain(mainDispatcher)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `placing the last word in order creates the wallet and returns it to Claim username`() = runTest(mainDispatcher) {
        val viewModel = viewModel(ConfirmMnemonicPayload.Purpose.CREATE_WALLET)

        viewModel.enterWords(mnemonic.wordList)
        advanceUntilIdle()

        coVerify(exactly = 1) { interactor.createWallet(match { it.contentEquals(mnemonic.entropy) }) }
        verify { router.returnCreatedWallet() }
    }

    @Test
    fun `the phrase confirmed from Settings is marked written down and returns to the backup status`() = runTest(mainDispatcher) {
        val viewModel = viewModel(ConfirmMnemonicPayload.Purpose.CONFIRM_BACKUP)

        viewModel.enterWords(mnemonic.wordList)
        advanceUntilIdle()

        coVerify(exactly = 1) { interactor.confirmPhraseWrittenDown() }
        coVerify(exactly = 0) { interactor.createWallet(any()) }
        verify { router.returnToBackupStatus() }
    }

    @Test
    fun `words in the wrong order create nothing`() = runTest(mainDispatcher) {
        val viewModel = viewModel(ConfirmMnemonicPayload.Purpose.CREATE_WALLET)

        viewModel.enterWords(mnemonic.wordList.reversed())
        advanceUntilIdle()

        coVerify(exactly = 0) { interactor.createWallet(any()) }
        verify(exactly = 0) { router.returnCreatedWallet() }
    }

    @Test
    fun `tapping Continue while the placed phrase is submitting creates the wallet once`() = runTest(mainDispatcher) {
        val pendingCreation = CompletableDeferred<Result<Unit>>()
        coEvery { interactor.createWallet(any()) } coAnswers { pendingCreation.await() }
        val viewModel = viewModel(ConfirmMnemonicPayload.Purpose.CREATE_WALLET)
        viewModel.enterWords(mnemonic.wordList)

        viewModel.onContinue()
        pendingCreation.complete(Result.success(Unit))
        advanceUntilIdle()

        coVerify(exactly = 1) { interactor.createWallet(any()) }
    }

    @Test
    fun `a failed wallet creation stays on the screen`() = runTest(mainDispatcher) {
        coEvery { interactor.createWallet(any()) } returns Result.failure(IllegalStateException("Accounts not written"))
        val viewModel = viewModel(ConfirmMnemonicPayload.Purpose.CREATE_WALLET)

        viewModel.enterWords(mnemonic.wordList)
        advanceUntilIdle()

        verify(exactly = 0) { router.returnCreatedWallet() }
        verify(exactly = 0) { router.back() }
    }

    @Test
    fun `Continue after a failed wallet creation tries again`() = runTest(mainDispatcher) {
        coEvery { interactor.createWallet(any()) } returns Result.failure(IllegalStateException("Accounts not written"))
        val viewModel = viewModel(ConfirmMnemonicPayload.Purpose.CREATE_WALLET)
        viewModel.enterWords(mnemonic.wordList)
        advanceUntilIdle()

        coEvery { interactor.createWallet(any()) } returns Result.success(Unit)
        viewModel.onContinue()
        advanceUntilIdle()

        coVerify(exactly = 2) { interactor.createWallet(any()) }
        verify { router.returnCreatedWallet() }
    }

    @Test
    fun `a double tap on a bank word places it once`() = runTest(mainDispatcher) {
        val viewModel = viewModel(ConfirmMnemonicPayload.Purpose.CREATE_WALLET)
        val tappedWord = viewModel.confirmationState.value.allWords.first()

        viewModel.onAdd(tappedWord)
        viewModel.onAdd(tappedWord)

        assertEquals(listOf(tappedWord), viewModel.confirmationState.value.addedWords)
    }

    private fun viewModel(purpose: ConfirmMnemonicPayload.Purpose): ConfirmMnemonicViewModel {
        val payload = ConfirmMnemonicPayload(mnemonic.toParcelable(), purpose)
        val savedStateHandle = SavedStateHandle(mapOf(ConfirmMnemonicPayload::class.java.name to payload))

        return ConfirmMnemonicViewModel(savedStateHandle, router, interactor)
    }

    private fun ConfirmMnemonicViewModel.enterWords(words: List<String>) {
        val shuffledWords = confirmationState.value.allWords.toMutableList()

        words.forEach { value ->
            val word = shuffledWords.first { it.value == value }
            shuffledWords.remove(word)
            onAdd(word)
        }
    }
}
