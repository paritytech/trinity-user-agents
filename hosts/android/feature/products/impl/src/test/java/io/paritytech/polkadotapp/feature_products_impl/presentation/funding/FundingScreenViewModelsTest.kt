package io.paritytech.polkadotapp.feature_products_impl.presentation.funding

import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingFixtures.entry
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingFixtures.flow
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.screens.FundingAmountViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import uniffi.truapi.FundingRail

class FundingScreenViewModelsTest {
    private val testDispatcher = StandardTestDispatcher()
    private val service = FakeFunding()

    @Before
    fun setUp() = Dispatchers.setMain(testDispatcher)

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun `the amount is quoted once the user stops typing for 0_6 s`() = runTest(testDispatcher) {
        val sheet = FakeFundingSheet(flow(), entry())
        val model = FundingAmountViewModel(sheet, service, service)

        model.onKey(FundingKey.Digit('5'))
        advanceTimeBy(300)
        model.onKey(FundingKey.Digit('0'))
        advanceTimeBy(599)
        runCurrent()
        assertEquals(emptyList<String>(), sheet.actions)

        advanceTimeBy(2)
        runCurrent()
        assertEquals(listOf("requote"), sheet.actions)
        assertEquals("50", sheet.flow.value?.amountText)
    }

    @Test
    fun `continuing with a quote still waiting asks it at once`() = runTest(testDispatcher) {
        val sheet = FakeFundingSheet(flow(), entry())
        val model = FundingAmountViewModel(sheet, service, service)
        model.state.launchIn(backgroundScope)
        model.onKey(FundingKey.Digit('5'))
        runCurrent()

        model.onContinue()
        advanceUntilIdle()

        assertEquals(listOf("requote"), sheet.actions)
    }

    @Test
    fun `switching rail drops the quotes on screen`() = runTest(testDispatcher) {
        val sheet = FakeFundingSheet(flow(), entry())
        val model = FundingAmountViewModel(sheet, service, service)

        model.onRailSelected(FundingRail.BANK)

        assertEquals(listOf("quote null"), service.calls)
        assertEquals(FundingRail.BANK, sheet.flow.value?.rail)
    }
}
