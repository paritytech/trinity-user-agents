package io.paritytech.polkadotapp.feature_products_impl.presentation.funding

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModelStore
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.network.binding.intoBalance
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FakeFundingCore
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingFlowInteractor
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingIntentId
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingProviderBrand
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingFixtures.entry
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import io.paritytech.polkadotapp.test_shared.FakeTimeProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.truapi.FundingDirection
import uniffi.truapi.ProductId

class FundingSheetViewModelTest {
    private val testDispatcher = StandardTestDispatcher()
    private val service = FakeFunding()
    private val router = mockk<ProductsRouter>(relaxed = true)
    private val interactor = mockk<FundingFlowInteractor> {
        coEvery { cashPrecision() } returns FundingFixtures.CASH_PRECISION
        coEvery { spendable() } returns Result.failure(IllegalStateException("unread"))
        coEvery { brand(any()) } answers { FundingProviderBrand(firstArg(), firstArg<ProductId>().value, null) }
    }

    @Before
    fun setUp() = Dispatchers.setMain(testDispatcher)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun sheet() = FundingSheetViewModel(
        SavedStateHandle(mapOf(FundingBottomSheet.SESSION_ID to "intent")),
        service,
        service,
        interactor,
        router,
        testCashFormat(),
        FakeTimeProvider { 0L },
    )

    @Test
    fun `a session being set up opens on its amount`() = runTest(testDispatcher) {
        service.entry.emit(entry())
        val sheet = sheet()
        advanceUntilIdle()

        assertEquals(FundingScreen.AMOUNT, sheet.screen.value?.screen)
    }

    // Restored after process death, or left behind by the core: nothing waits on the sheet any more.
    @Test
    fun `a session gone before it ended takes the sheet down`() = runTest(testDispatcher) {
        service.entry.emit(entry())
        val sheet = sheet()
        advanceUntilIdle()

        service.entry.emit(null)
        advanceUntilIdle()

        assertTrue(sheet.isClosed)
        coVerify { router.closeFundingOverlay(FundingIntentId("intent")) }
    }

    @Test
    fun `a withdrawal waits for the balance before it can go ahead`() = runTest(testDispatcher) {
        val withdrawal = entry(session = FakeFundingCore.session("intent").copy(direction = FundingDirection.OUT))
        service.entry.emit(withdrawal)
        val unread = sheet()
        advanceUntilIdle()
        unread.update { it.withAmountText("5") }
        advanceUntilIdle()
        assertEquals(false, unread.flow.value?.canContinue)

        coEvery { interactor.spendable() } returns Result.success(1_000_000_000.intoBalance())
        val read = sheet()
        advanceUntilIdle()
        read.update { it.withAmountText("5") }
        advanceUntilIdle()
        assertEquals(true, read.flow.value?.canContinue)
    }

    @Test
    fun `the selection on screen is reported to the core`() = runTest(testDispatcher) {
        service.entry.emit(entry())
        sheet()
        advanceUntilIdle()

        assertEquals("select CARD null null", service.calls.first())
    }

    @Test
    fun `closing or clearing the sheet leaves the session`() = runTest(testDispatcher) {
        service.entry.emit(entry())
        val sheet = sheet()
        advanceUntilIdle()

        sheet.onBack()
        advanceUntilIdle()
        ViewModelStore().apply { put("sheet", sheet) }.clear()

        assertEquals(2, service.calls.count { it == "leave" })
        coVerify { router.closeFundingOverlay(FundingIntentId("intent")) }
    }
}
