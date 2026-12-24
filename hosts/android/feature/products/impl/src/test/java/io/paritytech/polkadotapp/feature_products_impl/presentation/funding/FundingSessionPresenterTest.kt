package io.paritytech.polkadotapp.feature_products_impl.presentation.funding

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.mockk.verify
import io.paritytech.polkadotapp.common.presentation.notification.AppNotification
import io.paritytech.polkadotapp.common.presentation.notification.AppNotificationText
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingFlowInteractor
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingFrameEvent
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingFrameRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingFrameRequestId
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingIntentId
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingProviderBrand
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingFixtures.entry
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingFixtures.ramp
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.frame.FundingFrames
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import uniffi.truapi.FundingFrameTarget

class FundingSessionPresenterTest {
    private val service = FakeFunding()
    private val router = mockk<ProductsRouter>(relaxed = true)
    private val notifier = mockk<AppNotifier>(relaxed = true)
    private val interactor = mockk<FundingFlowInteractor> {
        coEvery { brand(ramp) } returns FundingProviderBrand(ramp, "Ramp", null)
    }
    private val request = FundingFrameRequest(FundingFrameRequestId("frame-1"), INTENT, ramp, FundingFrameTarget.App("/kyc"))

    private fun TestScope.presenting(): Pair<FundingSessionPresenter, FundingFrames> {
        val frames = FundingFrames(mockk(), mockk(), notifier, testDispatchers())
        val presenter = FundingSessionPresenter(
            service,
            service,
            frames,
            router,
            interactor,
            notifier,
            mockk { every { applicationContext.getString(any(), any()) } answers { "${(it.invocation.args[1] as Array<*>)[0]} wants to show a screen" } },
            backgroundScope,
            testDispatchers(),
        )
        backgroundScope.launch { presenter.present() }
        runCurrent()
        return presenter to frames
    }

    @Test
    fun `a new session's sheet opens when the core asks`() = runTest {
        presenting()

        service.requestQueue.emit(entry())
        runCurrent()

        coVerify { router.openFundingOverlay(INTENT) }
    }

    @Test
    fun `a provider's screen opens at once over its session's sheet`() = runTest {
        coEvery { router.isFundingOverlayShown(INTENT) } returns true
        service.waitingFrames += INTENT
        presenting()

        service.eventQueue.emit(FundingFrameEvent.Requested(INTENT, ramp))
        runCurrent()

        assertEquals(listOf("openProviderFrame intent"), service.calls)
        verify(exactly = 0) { notifier.notify(any()) }
    }

    @Test
    fun `the screen the core presents opens over whatever is on screen`() = runTest {
        val (_, frames) = presenting()

        service.eventQueue.emit(FundingFrameEvent.Opened(request))
        runCurrent()

        assertNotNull(frames.get(FundingFrameRequestId("frame-1")))
        coVerify { router.openFundingProviderFrame(request) }
    }

    @Test
    fun `away from its session, a provider's screen waits for a tap on the notice`() = runTest {
        coEvery { router.isFundingOverlayShown(INTENT) } returns false
        val notice = slot<AppNotification>()
        every { notifier.notify(capture(notice)) } returns Unit
        service.entry.emit(entry(session = FundingFixtures.entry().session?.copy(providerId = ramp), isPresented = false))
        presenting()

        service.waitingFrames += INTENT
        service.eventQueue.emit(FundingFrameEvent.Requested(INTENT, ramp))
        runCurrent()
        assertEquals(emptyList<String>(), service.calls)
        assertEquals(AppNotificationText.Plain("Ramp wants to show a screen"), notice.captured.text)

        (notice.captured as AppNotification.Tappable).onTap()
        runCurrent()
        coVerify { router.openFundingOverlay(INTENT) }
        assertEquals(listOf("openProviderFrame intent"), service.calls)
    }

    @Test
    fun `a screen still waiting when the app's screens come back is told of again`() = runTest {
        coEvery { router.isFundingOverlayShown(INTENT) } returns false
        val notice = slot<AppNotification>()
        every { notifier.notify(capture(notice)) } returns Unit
        val inFlight = entry(session = FundingFixtures.entry().session?.copy(providerId = ramp), isPresented = false)
        service.listed.value = listOf(inFlight, inFlight.copy(id = FundingIntentId("other")))
        service.waitingFrames += INTENT

        presenting()

        verify(exactly = 1) { notifier.notify(any()) }
        assertEquals(AppNotificationText.Plain("Ramp wants to show a screen"), notice.captured.text)
    }

    private companion object {
        val INTENT = FundingIntentId("intent")
    }
}
