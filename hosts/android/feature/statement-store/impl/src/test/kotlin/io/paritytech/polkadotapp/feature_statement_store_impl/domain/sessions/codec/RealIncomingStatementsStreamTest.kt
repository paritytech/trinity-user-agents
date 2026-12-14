package io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec

import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementStoreService
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementsPage
import io.paritytech.polkadotapp.feature_statement_store_api.domain.StatementStoreMessageProver
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivity
import io.paritytech.polkadotapp.feature_statement_store_impl.data.RealStatementStorePeer
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.Mockito.mock
import kotlin.time.Duration.Companion.seconds

class RealIncomingStatementsStreamTest {
    private val peer = RealStatementStorePeer(
        KnownChains(people = "people", assetHub = "hub", bulletIn = "bulletin", hydration = null),
    )
    private val statementStoreService: StatementStoreService = mock(StatementStoreService::class.java)

    @Test
    fun `goes through the session's tracker when the stream subscribes`() = runBlocking<Unit> {
        whenever(statementStoreService.subscribeStatements(any())).thenReturn(
            flow {
                emit(Result.success(StatementsPage(statements = emptyList(), isComplete = true)))
                awaitCancellation()
            }
        )
        val stream = RealIncomingStatementsStream(
            topicsProvider = { flowOf(emptyList()) },
            statementStoreService = statementStoreService,
            prover = mock(StatementStoreMessageProver::class.java),
            decoder = mock(StatementDecoder::class.java),
            subscriptionTracker = peer,
        )
        val firstPage = CompletableDeferred<Unit>()
        val collection = launch { stream.subscribe().collect { firstPage.complete(Unit) } }

        withTimeout(TIMEOUT) { firstPage.await() }
        val seen = peer.observeActivity().first()
        collection.cancelAndJoin()

        assertEquals(StatementStoreActivity.Answered, seen)
    }

    private companion object {
        val TIMEOUT = 5.seconds
    }
}
