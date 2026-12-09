package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import dagger.Lazy
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.parity.truapi.HostBridge
import io.parity.truapi.TrUAPIHostRuntime
import io.parity.truapi.TrUAPIProductExecution
import io.paritytech.polkadotapp.common.data.storage.preferences.encrypted.EncryptedPreferences
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import io.paritytech.polkadotapp.feature_products_api.domain.game.ProductGameReminder
import io.paritytech.polkadotapp.feature_products_impl.domain.hostApi.HostApiInteractor
import io.paritytech.polkadotapp.feature_products_impl.domain.hostApi.navigation.NavigationPolicy
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.PermissionAuthorizationChanges
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaHost.ExpandedCardFace
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.stubbing.Answer
import uniffi.truapi.AccountAccessReview
import uniffi.truapi.ExecutableKind
import uniffi.truapi.ExpandedCardFaceOutcome
import uniffi.truapi.HostLocaleSubscribeItem
import uniffi.truapi.HostRejection
import uniffi.truapi.PermissionDecision
import uniffi.truapi.ProductId
import uniffi.truapi.ProfileDisclosureReview
import uniffi.truapi.UserConfirmationReview
import uniffi.truapi.WsBridgeEndpoint

@OptIn(ExperimentalCoroutinesApi::class)
class ProductTrUAPIHostBridgeTest {
    private val refusingCore = Answer<Any> { throw IllegalStateException("loopback port unavailable") }

    private val gameReminder = mockk<ProductGameReminder>(relaxUnitFun = true)
    private val game = ProductId.parse("game.dot").getOrThrow()

    @Before
    fun setMainDispatcher() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun resetMainDispatcher() = Dispatchers.resetMain()

    private fun TestScope.bridge(
        scope: CoroutineScope = CoroutineScope(StandardTestDispatcher(testScheduler)),
        hostApiInteractor: HostApiInteractor = mock(HostApiInteractor::class.java),
        launcher: TrUAPIConfirmationLauncher = mock(TrUAPIConfirmationLauncher::class.java),
    ) = ProductTrUAPIHostBridge(
        hostApiInteractor = hostApiInteractor,
        chainHttpClient = OkHttpClient(),
        encryptedPreferences = mock(EncryptedPreferences::class.java),
        confirmationLauncher = launcher,
        appLifecycleObserver = mockk { every { subscribe() } returns emptyFlow() },
        networkStateService = mockk { every { defaultNetwork } returns MutableStateFlow(null) },
        dotNsTldProvider = mock(DotNsTldProvider::class.java),
        hostLocale = mockk {
            coEvery { current() } returns HostLocaleSubscribeItem("en-US", "UTC")
            every { updates } returns emptyFlow()
        },
        context = mock(android.content.Context::class.java),
        mediaFactory = mock(io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia.NativeMediaBackendFactory::class.java).also {
            org.mockito.Mockito.`when`(it.create(ProductId.parse("game.dot").getOrThrow()))
                .thenReturn(mock(io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia.NativeMediaBackend::class.java))
        },
        permissionRepository = Lazy { mockk(relaxed = true) },
        permissionChanges = PermissionAuthorizationChanges(),
        productGameReminder = gameReminder,
        extensionVersions = mockk(),
        coreEventLogger = CoreEventLogger { _, _, _, _ -> },
        scope = scope,
    )

    @Test
    fun `a core that refuses to open the execution fails the attach instead of throwing`() = runTest {
        val outcome = bridge().attach(
            runtime = mock(TrUAPIHostRuntime::class.java, refusingCore),
            productId = ProductId.parse("game.dot").getOrThrow(),
            chains = EMPTY_CHAINS,
            navigationPolicy = NavigationPolicy.DeeplinkNavigation(onDeeplinkNavigation = {}),
            kind = ExecutableKind.APP,
            onPermissionRevoked = {},
            onReadyToInject = {},
        )

        assertTrue(outcome.isFailure)
    }

    // The worker supervisor never holds the bridge; it stops a worker by cancelling the scope it
    // handed in. That cancel is what has to close the execution, or every card scrolled off screen
    // leaves its execution, loopback registration and chain sockets alive for the whole process.
    @Test
    fun `cancelling the owning scope closes the execution`() = runTest {
        val scope = CoroutineScope(StandardTestDispatcher(testScheduler))
        val execution = mockk<TrUAPIProductExecution>(relaxUnitFun = true) {
            every { startWsBridge(any()) } returns WsBridgeEndpoint(port = 1u, token = "token")
            every { isClosed() } returns false
        }
        val runtime = mockk<TrUAPIHostRuntime> {
            every { openProductExecution(any(), any(), any(), any()) } returns execution
        }
        val bridge = bridge(scope, hostApiInteractor = mockk { every { subscribeTheme() } returns emptyFlow() })

        bridge.attach(
            runtime = runtime,
            productId = ProductId.parse("game.dot").getOrThrow(),
            chains = EMPTY_CHAINS,
            navigationPolicy = NavigationPolicy.DeeplinkNavigation(onDeeplinkNavigation = {}),
            kind = ExecutableKind.WORKER,
            onPermissionRevoked = {},
            onReadyToInject = {},
        )
        scope.cancel()
        advanceUntilIdle()

        verify { execution.stopWsBridge() }
        verify { execution.close() }
    }

    private suspend fun TestScope.attachCapturingBridge(
        card: ExpandedCardFace? = null,
        launcher: TrUAPIConfirmationLauncher = mock(TrUAPIConfirmationLauncher::class.java),
        kind: ExecutableKind = ExecutableKind.WIDGET,
    ): HostBridge {
        var opened: HostBridge? = null
        val runtime = mock(TrUAPIHostRuntime::class.java, Answer<Any> { invocation ->
            opened = invocation.getArgument(0)
            throw IllegalStateException("captured")
        })
        bridge(launcher = launcher).attach(
            runtime = runtime,
            productId = game,
            chains = EMPTY_CHAINS,
            navigationPolicy = NavigationPolicy.DeeplinkNavigation(onDeeplinkNavigation = {}),
            kind = kind,
            card = card,
            onPermissionRevoked = {},
            onReadyToInject = {},
        )
        return checkNotNull(opened)
    }

    @Test
    fun `profile permission and action await an explicit decision`() = runTest {
        val requester = ProductId.parse("seity.paseo").getOrThrow()
        val review = UserConfirmationReview.ProfileDisclosure(ProfileDisclosureReview(requester))
        for (permissionCallback in listOf(true, false)) {
            for (approved in listOf(true, false)) {
                val launcher = mockk<TrUAPIConfirmationLauncher>()
                val prompt = CompletableDeferred<TrUAPIConfirmation>()
                val answer = CompletableDeferred<PermissionDecision>()
                coEvery { launcher.awaitDecision(any()) } coAnswers {
                    prompt.complete(firstArg())
                    answer.await()
                }
                val callbacks = attachCapturingBridge(launcher = launcher, kind = ExecutableKind.APP)
                val pending = async {
                    if (permissionCallback) callbacks.confirmPermission(review) else callbacks.confirmUserAction(review)
                }
                advanceUntilIdle()
                assertTrue(prompt.isCompleted)
                assertFalse(pending.isCompleted)
                assertEquals(requester, (prompt.await() as TrUAPIConfirmation.ProfileDisclosure).requesterProductId)
                answer.complete(if (approved) PermissionDecision.ALLOW_ONCE else PermissionDecision.DENY)
                val expected: Any = when {
                    !permissionCallback -> approved
                    approved -> PermissionDecision.ALLOW_ALWAYS
                    else -> PermissionDecision.DENY
                }
                assertEquals(expected, pending.await())
            }
        }
    }

    @Test
    fun `a failed profile prompt does not return a permission decision`() = runTest {
        val launcher = mockk<TrUAPIConfirmationLauncher>()
        coEvery { launcher.awaitDecision(any()) } throws HostRejection.Rejected("review unavailable")
        val callbacks = attachCapturingBridge(launcher = launcher, kind = ExecutableKind.APP)
        val review = UserConfirmationReview.ProfileDisclosure(ProfileDisclosureReview(game))

        try {
            callbacks.confirmPermission(review)
            fail("A failed prompt must not return a permission decision")
        } catch (failure: HostRejection.Rejected) {
            assertEquals("review unavailable", failure.reason)
        }
    }

    @Test
    fun `account access permission still preserves the user decision`() = runTest {
        val target = ProductId.parse("target.dot").getOrThrow()
        val review = UserConfirmationReview.AccountAccess(AccountAccessReview(game, target))
        for (approved in listOf(true, false)) {
            val launcher = mockk<TrUAPIConfirmationLauncher>()
            coEvery { launcher.awaitDecision(any()) } returns if (approved) PermissionDecision.ALLOW_ONCE else PermissionDecision.DENY
            val callbacks = attachCapturingBridge(launcher = launcher, kind = ExecutableKind.APP)

            assertEquals(
                if (approved) PermissionDecision.ALLOW_ALWAYS else PermissionDecision.DENY,
                callbacks.confirmPermission(review),
            )
        }
    }

    // Only a session drawn under a card has a face to move; any other session must say so rather
    // than pretend.
    @Test
    fun `a product that is not under a card cannot move a face`() = runTest {
        val hostBridge = attachCapturingBridge(card = null)

        assertEquals(ExpandedCardFaceOutcome.UNSUPPORTED, hostBridge.setExpandedCardFaceShown(true))
    }

    @Test
    fun `a product under a card asks that card and gets its answer`() = runTest {
        val asked = mutableListOf<Boolean>()
        val hostBridge = attachCapturingBridge(ExpandedCardFace { shown ->
            asked += shown
            ExpandedCardFaceOutcome.USER_MOVING
        })

        val outcome = hostBridge.setExpandedCardFaceShown(false)

        assertEquals(listOf(false), asked)
        assertEquals(ExpandedCardFaceOutcome.USER_MOVING, outcome)
    }

    @Test
    fun `the game bridge schedules and cancels for the calling product`() = runTest {
        withScheduleOutcome(Result.success(Unit))
        val gameBridge = bridge().gameBridge(game)

        gameBridge.scheduleReminder(1_000u)
        gameBridge.cancelReminder()

        coVerify {
            gameReminder.schedule(game, 1_000)
            gameReminder.cancelByProduct(game)
        }
    }

    @Test
    fun `the game bridge rejects a schedule the reminder fails`() = runTest {
        withScheduleOutcome(Result.failure(IllegalStateException("notifications are not allowed")))
        val gameBridge = bridge().gameBridge(game)

        val outcome = runCatching { gameBridge.scheduleReminder(1_000u) }

        assertEquals("notifications are not allowed", (outcome.exceptionOrNull() as? HostRejection.Rejected)?.reason)
    }

    private fun withScheduleOutcome(outcome: Result<Unit>) {
        coEvery { gameReminder.schedule(game, 1_000) } returns outcome
    }
}
