package io.paritytech.polkadotapp.feature_statement_store_impl.data

import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivity
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Duration.Companion.seconds

class RealStatementStorePeerTest {
    private val peer = RealStatementStorePeer(
        KnownChains(people = "people", assetHub = "hub", bulletIn = "bulletin", hydration = null),
    )

    @Test
    fun `is idle when nothing is open`() = runBlocking<Unit> {
        assertEquals(StatementStoreActivity.Idle, activity())
    }

    @Test
    fun `is waiting when an open subscription has sent nothing`() = runBlocking<Unit> {
        val subscription = Subscription()

        subscription.open {
            assertEquals(StatementStoreActivity.Waiting, activity())
        }
    }

    @Test
    fun `stays waiting when a page fails to parse`() = runBlocking<Unit> {
        val subscription = Subscription()

        subscription.open {
            subscription.sendFailedPage()

            assertEquals(StatementStoreActivity.Waiting, activity())
        }
    }

    @Test
    fun `is answered when one subscription answered and another still waits`() = runBlocking<Unit> {
        val answering = Subscription()
        val quiet = Subscription()

        answering.open {
            quiet.open {
                answering.sendPage()

                assertEquals(StatementStoreActivity.Answered, activity())
            }

            assertEquals(StatementStoreActivity.Answered, activity())
        }

        assertEquals(StatementStoreActivity.Idle, activity())
    }

    @Test
    fun `is waiting at once when an answered subscription hands over to a quiet replacement`() = runBlocking<Unit> {
        val first = Subscription()
        val second = Subscription()
        val seen = MutableStateFlow<StatementStoreActivity?>(null)
        val watching = launch { peer.observeActivity().collect { seen.value = it } }

        first.open {
            first.sendPage()
            seen.first { it == StatementStoreActivity.Answered }
        }
        second.open {
            withTimeout(1.seconds) { seen.first { it == StatementStoreActivity.Waiting } }
        }

        watching.cancelAndJoin()
    }

    @Test
    fun `is failed when a subscription ends on its own`() = runBlocking<Unit> {
        val subscription = Subscription()

        subscription.open {
            subscription.sendPage()
            subscription.complete()
        }

        assertEquals(StatementStoreActivity.Failed, activity())
    }

    @Test
    fun `is failed when a subscription errors after replying`() = runBlocking<Unit> {
        val subscription = Subscription()

        subscription.open {
            subscription.sendPage()
            subscription.error()
        }

        assertEquals(StatementStoreActivity.Failed, activity())
    }

    @Test
    fun `is failed when one subscription failed and another still waits`() = runBlocking<Unit> {
        val quiet = Subscription()
        val failing = Subscription()

        quiet.open {
            failing.open { failing.error() }

            assertEquals(StatementStoreActivity.Failed, activity())
        }
    }

    @Test
    fun `is answered when one subscription answered and another failed`() = runBlocking<Unit> {
        val failing = Subscription()
        val answering = Subscription()

        answering.open {
            failing.open { failing.error() }
            answering.sendPage()

            assertEquals(StatementStoreActivity.Answered, activity())
        }
    }

    @Test
    fun `is waiting when a subscription opens after earlier failures`() = runBlocking<Unit> {
        val failing = Subscription()
        val next = Subscription()

        failing.open { failing.error() }
        next.open {
            assertEquals(StatementStoreActivity.Waiting, activity())
        }
    }

    @Test
    fun `is idle when a collector stops at the first page`() = runBlocking<Unit> {
        val subscription = Subscription()

        coroutineScope {
            val taken = launch { subscription.takeFirst() }
            subscription.sendPage()
            taken.join()
        }

        assertEquals(StatementStoreActivity.Idle, activity())
    }

    private suspend fun activity(): StatementStoreActivity = peer.observeActivity().first()

    // Driven page by page so every assertion runs after the page landed.
    private inner class Subscription {
        private val pages = Channel<Result<String>>()
        private val opened = CompletableDeferred<Unit>()
        private var delivered = CompletableDeferred<Unit>()
        private var collection: Job? = null

        private val source = flow {
            opened.complete(Unit)
            emitAll(pages.receiveAsFlow())
        }

        suspend fun open(actions: suspend () -> Unit) = coroutineScope {
            start(this)

            try {
                opened.await()
                actions()
            } finally {
                stop()
            }
        }

        suspend fun takeFirst() {
            peer.track(source).first()
            delivered.complete(Unit)
        }

        suspend fun sendPage() = deliver(Result.success("page"))

        suspend fun sendFailedPage() = deliver(Result.failure(IllegalStateException("unreadable page")))

        suspend fun error() {
            pages.close(IllegalStateException("subscription dropped"))
            collection?.join()
        }

        suspend fun complete() {
            pages.close()
            collection?.join()
        }

        private fun start(scope: CoroutineScope) {
            collection = scope.launch {
                peer.track(source)
                    .catch { cause -> if (cause !is IllegalStateException) throw cause }
                    .collect { delivered.complete(Unit) }
            }
        }

        private suspend fun stop() {
            collection?.let {
                it.cancel()
                it.join()
            }
            collection = null
        }

        private suspend fun deliver(page: Result<String>) {
            delivered = CompletableDeferred()
            pages.send(page)
            delivered.await()
        }
    }
}
