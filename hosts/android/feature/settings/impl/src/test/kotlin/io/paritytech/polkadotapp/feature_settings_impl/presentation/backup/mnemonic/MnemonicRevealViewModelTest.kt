package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.mnemonic

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.mockk.verify
import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.novasama.substrate_sdk_android.encrypt.mnemonic.MnemonicCreator
import io.paritytech.polkadotapp.common.presentation.loading.firstLoaded
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.ConfirmMnemonicPayload
import io.paritytech.polkadotapp.feature_settings_impl.SettingsRouter
import io.paritytech.polkadotapp.feature_settings_impl.domain.interactors.MnemonicRevealInteractor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class MnemonicRevealViewModelTest {
    private val mnemonic: Mnemonic = MnemonicCreator.randomMnemonic(Mnemonic.Length.TWELVE)
    private val isConfirmationRelevant = MutableStateFlow(Result.success(false))
    private val router = mockk<SettingsRouter>(relaxed = true)
    private val interactor = mockk<MnemonicRevealInteractor> {
        coEvery { getMnemonic() } returns mnemonic
        every { observeIsFirstTimePhraseConfirmationRelevant() } returns isConfirmationRelevant
    }

    private val mainDispatcher = StandardTestDispatcher()

    @Before
    fun setUp() {
        Dispatchers.setMain(mainDispatcher)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `shows the wallet's phrase in order`() = runTest(mainDispatcher) {
        val viewModel = loadedViewModel()

        val words = viewModel.words.firstLoaded()

        assertEquals(mnemonic.wordList, words.map { it.value })
    }

    @Test
    fun `hides Written down when the phrase needs no first confirmation`() = runTest(mainDispatcher) {
        isConfirmationRelevant.value = Result.success(false)

        val viewModel = loadedViewModel()

        assertFalse(viewModel.isWrittenDownActionVisible.value)
    }

    @Test
    fun `hides Written down when the backup record is unreadable`() = runTest(mainDispatcher) {
        isConfirmationRelevant.value = Result.failure(IllegalStateException("Unreadable"))

        val viewModel = loadedViewModel()

        assertFalse(viewModel.isWrittenDownActionVisible.value)
    }

    @Test
    fun `shows Written down until the phrase is confirmed`() = runTest(mainDispatcher) {
        isConfirmationRelevant.value = Result.success(true)
        val viewModel = loadedViewModel()
        val visibleBefore = viewModel.isWrittenDownActionVisible.value

        isConfirmationRelevant.value = Result.success(false)
        advanceUntilIdle()

        assertTrue(visibleBefore)
        assertFalse(viewModel.isWrittenDownActionVisible.value)
    }

    @Test
    fun `Written down opens the confirmation of the shown phrase for the backup`() = runTest(mainDispatcher) {
        val payload = slot<ConfirmMnemonicPayload>()
        val viewModel = loadedViewModel()
        viewModel.revealMnemonic()

        viewModel.onWrittenDown()

        verify { router.openConfirmMnemonic(capture(payload)) }
        assertEquals(ConfirmMnemonicPayload.Purpose.CONFIRM_BACKUP, payload.captured.purpose)
        assertArrayEquals(mnemonic.entropy, payload.captured.mnemonic.entropy)
    }

    @Test
    fun `Written down does nothing while the phrase is hidden`() = runTest(mainDispatcher) {
        val viewModel = loadedViewModel()

        viewModel.onWrittenDown()

        verify(exactly = 0) { router.openConfirmMnemonic(any()) }
    }

    // The phrase loads on a background dispatcher; a test that ends before it would leak its result into the next test.
    private suspend fun TestScope.loadedViewModel(): MnemonicRevealViewModel {
        val viewModel = MnemonicRevealViewModel(router, interactor)
        viewModel.words.firstLoaded()
        advanceUntilIdle()
        return viewModel
    }
}
