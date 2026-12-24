package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.Context
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.mockk.verify
import io.parity.truapi.HostBridge
import io.parity.truapi.LightClient
import io.parity.truapi.TrUAPIHostRuntime
import io.parity.truapi.TrUAPIProductExecution
import io.paritytech.polkadotapp.common.data.storage.preferences.encrypted.EncryptedPreferences
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import io.paritytech.polkadotapp.feature_products_api.domain.game.ProductGameReminder
import io.paritytech.polkadotapp.feature_products_impl.domain.hostApi.HostApiInteractor
import io.paritytech.polkadotapp.feature_products_impl.domain.hostApi.navigation.NavigationPolicy
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaHost.ExpandedCardCover
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.job
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.stubbing.Answer
import uniffi.truapi.CallingReview
import uniffi.truapi.ExpandedCardCoverOutcome
import uniffi.truapi.GameReminderPermission
import uniffi.truapi.HostRejection
import uniffi.truapi.HostRemindNextGameResponse
import uniffi.truapi.NativeProductExecution
import uniffi.truapi.ProductId
import uniffi.truapi.UserConfirmationReview
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WsBridgeEndpoint

class ProductTrUAPIHostBridgeTest {
    private val refusingCore = Answer<Any> { throw IllegalStateException("loopback port unavailable") }

    private val gameReminder = mockk<ProductGameReminder>(relaxUnitFun = true)
    private val game = ProductId.parse("game.dot").getOrThrow()
    private val askedConfirmation = slot<TrUAPIConfirmation>()
    private val confirmationLauncher = mockk<TrUAPIConfirmationLauncher> {
        coEvery { awaitDecision(capture(askedConfirmation)) } returns false
    }

    private fun TestScope.bridge(
        scope: CoroutineScope = CoroutineScope(StandardTestDispatcher(testScheduler)),
        hostApiInteractor: HostApiInteractor = mock(HostApiInteractor::class.java),
    ) = ProductTrUAPIHostBridge(
        hostApiInteractor = hostApiInteractor,
        encryptedPreferences = mock(EncryptedPreferences::class.java),
        confirmationLauncher = confirmationLauncher,
        appLifecycleObserver = mockk { every { subscribe() } returns emptyFlow() },
        networkStateService = mockk { every { defaultNetwork } returns MutableStateFlow(null) },
        dotNsTldProvider = mock(DotNsTldProvider::class.java),
        productGameReminder = gameReminder,
        extensionVersions = mockk(),
        lightClient = LightClient(storage = mockk(), chains = emptySet()),
        coreEventLogger = CoreEventLogger(sink = { _, _, _, _ -> }, breadcrumbs = { _, _, _ -> }),
        scope = scope,
        context = mockk<Context>(),
        mediaFactory = mockk { every { create(any(), any()) } returns mockk(relaxed = true) },
    )

    @Test
    fun `a core that refuses to open the execution fails the attach instead of throwing`() = runTest {
        val outcome = bridge().attach(
            runtime = mock(TrUAPIHostRuntime::class.java, refusingCore),
            productId = ProductId.parse("game.dot").getOrThrow(),
            chains = EMPTY_CHAINS,
            navigationPolicy = NavigationPolicy.DeeplinkNavigation(onDeeplinkNavigation = {}),
            onReadyToInject = {},
        )

        assertTrue(outcome.isFailure)
    }

    @Test
    fun `cancelling the owning scope closes the execution`() = runTest {
        val scope = CoroutineScope(StandardTestDispatcher(testScheduler))
        val execution = mockk<TrUAPIProductExecution>(relaxUnitFun = true) {
            every { startWsBridge(any()) } returns WsBridgeEndpoint(port = 1u, token = "token")
        }
        val runtime = mockk<TrUAPIHostRuntime> {
            every { openAppExecution(any(), any(), any(), any(), any()) } returns execution
        }
        val bridge = bridge(scope, hostApiInteractor = mockk { every { subscribeTheme() } returns emptyFlow() })

        bridge.attach(
            runtime = runtime,
            productId = ProductId.parse("game.dot").getOrThrow(),
            chains = EMPTY_CHAINS,
            navigationPolicy = NavigationPolicy.DeeplinkNavigation(onDeeplinkNavigation = {}),
            onReadyToInject = {},
        )
        scope.coroutineContext.job.cancelAndJoin()

        verify { execution.close() }
    }

    @Test
    fun `a failed worker bootstrap reaches its caller before the connection is closed`() = runTest {
        val scope = CoroutineScope(StandardTestDispatcher(testScheduler))
        val failure = IllegalStateException("loopback port unavailable")
        val execution = mockk<NativeProductExecution>(relaxUnitFun = true) {
            every { startWsBridge(any()) } throws failure
        }
        val attempt = mockk<WorkerAttempt> {
            every { productId() } returns game
            every { openExecution(any()) } returns execution
        }

        val outcome = bridge(scope).attachWorker(
            attempt = attempt,
            productId = game,
            chains = EMPTY_CHAINS,
            navigationPolicy = NavigationPolicy.DeeplinkNavigation(onDeeplinkNavigation = {}),
            chat = null,
            onReadyToInject = {},
        )

        assertEquals(failure, outcome.exceptionOrNull())
        verify(exactly = 0) { execution.shutdown() }
        scope.coroutineContext.job.cancelAndJoin()
        verify(exactly = 1) { execution.close() }
    }

    private suspend fun TestScope.attachCapturingBridge(card: ExpandedCardCover?): HostBridge {
        var opened: HostBridge? = null
        val runtime = mock(TrUAPIHostRuntime::class.java, Answer<Any> { invocation ->
            opened = invocation.getArgument(0)
            throw IllegalStateException("captured")
        })
        bridge().attach(
            runtime = runtime,
            productId = game,
            chains = EMPTY_CHAINS,
            navigationPolicy = NavigationPolicy.DeeplinkNavigation(onDeeplinkNavigation = {}),
            card = card,
            onReadyToInject = {},
        )
        return checkNotNull(opened)
    }

    // Only a session drawn under a card has a card to cover; any other session must say so rather
    // than pretend.
    @Test
    fun `a product that is not under a card cannot cover one`() = runTest {
        val hostBridge = attachCapturingBridge(card = null)

        assertEquals(ExpandedCardCoverOutcome.UNSUPPORTED, hostBridge.setExpandedCardCovered(true))
    }

    @Test
    fun `a product under a card asks that card and gets its answer`() = runTest {
        val asked = mutableListOf<Boolean>()
        val hostBridge = attachCapturingBridge(ExpandedCardCover { covered ->
            asked += covered
            ExpandedCardCoverOutcome.USER_MOVING
        })

        val outcome = hostBridge.setExpandedCardCovered(true)

        assertEquals(listOf(true), asked)
        assertEquals(ExpandedCardCoverOutcome.USER_MOVING, outcome)
    }

    /**
     * A product's execution and the runtime both reach the same signing sheet, and its title must name the same
     * product whichever bridge the core asked: the caller, or else the product whose account signs, never the product
     * whose execution the request arrived on.
     */
    @Test
    fun `a signature with no caller is titled with the signing account's product, not the bridge's`() = runTest {
        val hostBridge = attachCapturingBridge(card = null)

        hostBridge.confirmUserAction(signRawReview(callingProductId = null, signer = SIGNER))

        assertEquals(SIGNER, askedConfirmation.captured.requesterProductId)
    }

    @Test
    fun `a call is confirmed in the app's own sheet`() = runTest {
        val hostBridge = attachCapturingBridge(card = null)

        hostBridge.confirmUserAction(callingReview(game))

        assertEquals(game, (askedConfirmation.captured as TrUAPIConfirmation.Calling).requesterProductId)
    }

    // The core stores a no, and leaves a rejected callback unanswered.
    @Test
    fun `a dismissed calling prompt is rejected, not refused`() = runTest {
        val hostBridge = attachCapturingBridge(card = null)
        coEvery { confirmationLauncher.awaitDecision(any()) } throws CancellationException("dismissed")

        val outcome = runCatching { hostBridge.confirmUserAction(callingReview(game)) }

        assertTrue(outcome.exceptionOrNull() is HostRejection)
    }

    @Test
    fun `a product cannot ask to call for another product`() = runTest {
        val hostBridge = attachCapturingBridge(card = null)

        assertEquals(false, hostBridge.confirmUserAction(callingReview(SIGNER)))
        coVerify(exactly = 0) { confirmationLauncher.awaitDecision(any()) }
    }

    @Test
    fun `the game bridge schedules and cancels for the calling product`() = runTest {
        withScheduleOutcome(Result.success(EVERY_PERMISSION_GRANTED))
        val gameBridge = bridge().gameBridge(game)

        gameBridge.scheduleReminder(1_000u)
        gameBridge.cancelReminder()

        coVerify {
            gameReminder.schedule(game, 1_000)
            gameReminder.cancel(game)
        }
    }

    @Test
    fun `the game bridge returns the permissions the reminder reported`() = runTest {
        withScheduleOutcome(Result.success(EVERY_PERMISSION_GRANTED))
        val gameBridge = bridge().gameBridge(game)

        val reply = gameBridge.scheduleReminder(1_000u)

        assertEquals(EVERY_PERMISSION_GRANTED, reply)
    }

    @Test
    fun `the game bridge rejects a schedule refused for the calendar with that reason`() = runTest {
        withScheduleOutcome(Result.failure(IllegalStateException("calendar access is turned off")))
        val gameBridge = bridge().gameBridge(game)

        val outcome = runCatching { gameBridge.scheduleReminder(1_000u) }

        assertEquals("calendar access is turned off", (outcome.exceptionOrNull() as? HostRejection.Rejected)?.reason)
    }

    @Test
    fun `the game bridge rejects a schedule the reminder fails`() = runTest {
        withScheduleOutcome(Result.failure(IllegalStateException("notifications are not allowed")))
        val gameBridge = bridge().gameBridge(game)

        val outcome = runCatching { gameBridge.scheduleReminder(1_000u) }

        assertEquals("notifications are not allowed", (outcome.exceptionOrNull() as? HostRejection.Rejected)?.reason)
    }

    private fun callingReview(product: ProductId) =
        UserConfirmationReview.Calling(CallingReview(product, network = ByteArray(32), account = ByteArray(32)))

    private fun withScheduleOutcome(outcome: Result<HostRemindNextGameResponse>) {
        coEvery { gameReminder.schedule(game, 1_000) } returns outcome
    }

    private companion object {
        val SIGNER = ProductId.parse("signer.dot").getOrThrow()
        val EVERY_PERMISSION_GRANTED = HostRemindNextGameResponse(
            alarm = GameReminderPermission.GRANTED,
            notifications = GameReminderPermission.GRANTED,
            calendar = GameReminderPermission.GRANTED,
        )
    }
}
