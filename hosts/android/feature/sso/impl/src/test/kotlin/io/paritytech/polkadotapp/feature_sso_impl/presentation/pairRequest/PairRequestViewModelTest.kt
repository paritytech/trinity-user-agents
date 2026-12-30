package io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest

import androidx.lifecycle.SavedStateHandle
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.notification.AppNotification
import io.paritytech.polkadotapp.common.presentation.notification.AppNotificationText
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.feature_chain_resources_api.domain.slotAllocator.NoFreeStmtStoreSlotsException
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_sso_impl.SsoRouter
import io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest.PairRequestInteractor
import io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest.pairedHostsThatPair
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.truapi.PairHostException
import uniffi.truapi.PairHostOutcome
import uniffi.truapi.PairHostReview
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata
import io.paritytech.polkadotapp.common.R as RCommon

@OptIn(ExperimentalCoroutinesApi::class)
class PairRequestViewModelTest {
    private val router = mockk<SsoRouter>(relaxed = true)
    private val notifier = mockk<AppNotifier>(relaxed = true)

    private val review = PairHostReview(
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata("Polkadot Desktop", "1.2.0", "macOS", null, null),
    )
    private val device = PairRequestDeviceUiModel("Polkadot Desktop", "1.2.0", "macOS")
    private val paired = PairHostOutcome.Paired(
        PairedHost(pairingId = 1L, peer = review.peer, metadata = review.metadata, pairedAt = 1_700_000_000uL)
    )

    @Before
    fun setUp() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    /** The code names the host only once the core has read it, and the core pairs on nothing but the user's approval. */
    @Test
    fun `the host is shown once the core has read the code and pairs when the user approves`() = runTest {
        val sheet = sheet(
            pairedHostsThatPair { confirm ->
                Result.success(if (confirm(review)) paired else PairHostOutcome.Declined)
            }
        )
        assertEquals(LoadingState.Loaded(PairRequestUiState.Confirmation(device)), sheet.state.value)
        verify(exactly = 0) { router.back() }

        sheet.onApproveClicked()

        val connected = AppNotificationText.Resource(RCommon.string.device_connected_notification)
        verify { notifier.notify(AppNotification.Success(connected)) }
        verify { router.back() }
    }

    @Test
    fun `closing the sheet also cancels a confirmation running on the core's callback scope`() = runTest {
        lateinit var answer: Deferred<Boolean>
        val sheet = sheet(
            pairedHostsThatPair { confirm ->
                answer = backgroundScope.async(Dispatchers.Main.immediate) { confirm(review) }
                answer.await()
                Result.success(paired)
            }
        )
        assertEquals(LoadingState.Loaded(PairRequestUiState.Confirmation(device)), sheet.state.value)

        sheet.onRejectClicked()
        sheet.cancel()

        verify(exactly = 1) { router.back() }
        assertTrue(answer.isCancelled)
        verify(exactly = 0) { notifier.notify(any()) }
    }

    @Test
    fun `approval is only accepted after review and the sheet shows progress until the core finishes`() = runTest {
        val read = CompletableDeferred<Unit>()
        val connected = CompletableDeferred<Unit>()
        val sheet = sheet(
            pairedHostsThatPair { confirm ->
                read.await()
                assertTrue(confirm(review))
                connected.await()
                Result.success(paired)
            }
        )

        sheet.onApproveClicked()
        read.complete(Unit)
        assertEquals(LoadingState.Loaded(PairRequestUiState.Confirmation(device)), sheet.state.value)

        sheet.onApproveClicked()
        assertEquals(LoadingState.Loaded(PairRequestUiState.Connecting(device)), sheet.state.value)
        verify(exactly = 0) { router.back() }

        connected.complete(Unit)
        verify(exactly = 1) { router.back() }
    }

    /** The user can free a slot by removing a device, which no other pairing failure lets them do. */
    @Test
    fun `a wallet with no slot left is told how many devices it can pair`() = runTest {
        val sheet = sheet(pairedHostsThatPair { Result.failure(NoFreeStmtStoreSlotsException(totalSlots = 3)) })

        assertEquals(LoadingState.Loaded(PairRequestUiState.LimitReached(totalSlots = 3)), sheet.state.value)
    }

    /** A sheet that closed on a failed pairing would look like one that paired. */
    @Test
    fun `a code the core cannot pair from shows the failure`() = runTest {
        val unreadable = PairHostException.UnreadableCode("not a pairing code")
        val sheet = sheet(pairedHostsThatPair { Result.failure(unreadable) })

        assertEquals(LoadingState.Error(unreadable), sheet.state.value)
        verify(exactly = 0) { router.back() }
    }

    /** The connected notice is a claim that the host can now sign in, which a declined pairing does not back. */
    @Test
    fun `a pairing the core reports as declined closes without the connected notice`() = runTest {
        sheet(pairedHostsThatPair { Result.success(PairHostOutcome.Declined) })

        verify { router.back() }
        verify(exactly = 0) { notifier.notify(any()) }
    }

    private fun sheet(pairedHosts: PairedHosts) = PairRequestViewModel(
        savedStateHandle = SavedStateHandle(mapOf(PairRequestPayload::class.java.name to PairRequestPayload(DEEPLINK))),
        router = router,
        interactor = PairRequestInteractor(pairedHosts, mockk<StatementStoreSlotAllocator>()),
        appNotifier = notifier,
    )

    private companion object {
        const val DEEPLINK = "polkadotapp://pair?handshake=0x01"
    }
}
