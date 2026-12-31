package io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest

import androidx.lifecycle.SavedStateHandle
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.notification.AppNotification
import io.paritytech.polkadotapp.common.presentation.notification.AppNotificationText
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_people_api.domain.PeopleCollection
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_sso_impl.SsoRouter
import io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest.PairRequestInteractor
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementSlotsForCollection
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlot
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlots
import io.paritytech.polkadotapp.test_shared.pairedDesktop
import io.paritytech.polkadotapp.test_shared.whenever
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
import org.mockito.Mockito.mock
import uniffi.truapi.PairHostException
import uniffi.truapi.PairHostOutcome
import uniffi.truapi.PairHostReview
import uniffi.truapi.PairingProposalMetadata
import io.paritytech.polkadotapp.common.R as RCommon

@OptIn(ExperimentalCoroutinesApi::class)
class PairRequestViewModelTest {
    private val slotAllocator = mock(StatementStoreSlotAllocator::class.java)
    private val router = mockk<SsoRouter>(relaxed = true)
    private val notifier = mockk<AppNotifier>(relaxed = true)

    private val desktop = pairedDesktop().copy(metadata = PairingProposalMetadata("Polkadot Desktop", "1.2.0", "macOS", null, null))
    private val review = PairHostReview(desktop.peer, desktop.metadata)
    private val device = PairRequestDeviceUiModel("Polkadot Desktop", "1.2.0", "macOS")
    private val paired = PairHostOutcome.Paired(desktop)

    @Before
    fun setUp() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun `closing the sheet also cancels a confirmation running on the core's callback scope`() = runTest {
        lateinit var answer: Deferred<Boolean>
        val sheet = sheet { confirm ->
            answer = backgroundScope.async(Dispatchers.Main.immediate) { confirm(review) }
            answer.await()
            Result.success(paired)
        }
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
        val sheet = sheet { confirm ->
            read.await()
            assertTrue(confirm(review))
            connected.await()
            Result.success(paired)
        }

        sheet.onApproveClicked()
        read.complete(Unit)
        assertEquals(LoadingState.Loaded(PairRequestUiState.Confirmation(device)), sheet.state.value)

        sheet.onApproveClicked()
        assertEquals(LoadingState.Loaded(PairRequestUiState.Connecting(device)), sheet.state.value)
        verify(exactly = 0) { notifier.notify(any()) }
        verify(exactly = 0) { router.back() }

        connected.complete(Unit)
        val notice = AppNotificationText.Resource(RCommon.string.device_connected_notification)
        verify(exactly = 1) { notifier.notify(AppNotification.Success(notice)) }
        verify(exactly = 1) { router.back() }
    }

    @Test
    fun `a wallet with no slot left is told how many devices it can pair`() = runTest {
        val people = StatementSlotsForCollection(PeopleCollection.People, List(2) { mockk<StatementStoreSlot.Taken>() })
        val lite = StatementSlotsForCollection(PeopleCollection.LitePeople, listOf(StatementStoreSlot.Free(0u)))
        whenever(slotAllocator.allocations()).thenReturn(Result.success(StatementStoreSlots(listOf(people, lite))))

        val sheet = sheet { Result.failure(PairHostException.NoFreeSlot()) }

        assertEquals(LoadingState.Loaded(PairRequestUiState.LimitReached(totalSlots = 3)), sheet.state.value)
    }

    @Test
    fun `an unreadable or unanswered code keeps the core's error on screen`() = runTest {
        val unreadable = PairHostException.UnreadableCode("not a pairing code")
        val unanswered = PairHostException.Unanswered("the wallet did not answer")

        for (error in listOf(unreadable, unanswered)) {
            val sheet = sheet { Result.failure(error) }

            assertEquals(LoadingState.Error(error), sheet.state.value)
        }
        verify(exactly = 0) { router.back() }
    }

    @Test
    fun `a pairing the core reports as declined closes without the connected notice`() = runTest {
        sheet { Result.success(PairHostOutcome.Declined) }

        verify { router.back() }
        verify(exactly = 0) { notifier.notify(any()) }
    }

    private fun sheet(
        pairing: suspend (confirm: suspend (PairHostReview) -> Boolean) -> Result<PairHostOutcome>,
    ): PairRequestViewModel {
        // MockK cannot stub the context parameter on pair.
        val pairedHosts = object : PairedHosts by mockk() {
            context(diagnostics: StalenessReportCollector)
            override suspend fun pair(deeplink: String, confirm: suspend (PairHostReview) -> Boolean) = pairing(confirm)
        }

        return PairRequestViewModel(
            savedStateHandle = SavedStateHandle(mapOf(PairRequestPayload::class.java.name to PairRequestPayload(DEEPLINK))),
            router = router,
            interactor = PairRequestInteractor(pairedHosts, slotAllocator),
            appNotifier = notifier,
        )
    }

    private companion object {
        const val DEEPLINK = "polkadotapp://pair?handshake=0x01"
    }
}
