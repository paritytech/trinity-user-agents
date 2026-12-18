package io.parity.truapi

import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.truapi.HostRejection
import uniffi.truapi.StackFetchAnswer
import uniffi.truapi.StackFetchRequest
import uniffi.truapi.StackStatus
import java.util.concurrent.TimeUnit
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime

// The iOS package tests its URLSession fetch case for case, so both hosts answer the core alike.
class StackCallbackAdapterTest {
    private val server = MockWebServer()
    private val adapter = StackCallbackAdapter(IgnoredStatus)

    @Before
    fun start() = server.start()

    @After
    fun tearDown() = server.close()

    @Test
    fun `the answer comes back with its ETag`() {
        server.enqueue(MockResponse.Builder().code(200).addHeader("ETag", "\"7\"").body("{}").build())

        assertEquals(
            listOf(answered(200, etag = "\"7\"", body = "{}"), null),
            listOf(fetch(ifNoneMatch = null).fields(), server.takeRequest().headers["If-None-Match"]),
        )
    }

    @Test
    fun `the ETag the core holds is sent as If-None-Match`() {
        server.enqueue(MockResponse.Builder().code(304).build())

        assertEquals(
            listOf(answered(304), "\"7\""),
            listOf(fetch(ifNoneMatch = "\"7\"").fields(), server.takeRequest().headers["If-None-Match"]),
        )
    }

    // The core refuses a body past `maxBytes`, so the rest of it is not read.
    @Test
    fun `reading stops once the body passes the limit`() {
        server.enqueue(MockResponse.Builder().code(200).body("abcdef").build())

        assertEquals(answered(200, body = "abcd"), fetch(ifNoneMatch = null, maxBytes = 3u).fields())
    }

    // The core reads only a 200's body, so the host does not wait for an error page to finish.
    @Test
    fun `an error status comes back without its body`() {
        server.enqueue(MockResponse.Builder().code(503).body("<html>").build())

        assertEquals(answered(503), fetch(ifNoneMatch = null).fields())
    }

    // The descriptor's URL rules cover only the URL in the stack's link, so the redirect itself is the answer.
    @Test
    fun `a redirect is answered, not followed`() {
        val elsewhere = server.url("/elsewhere").toString()
        server.enqueue(MockResponse.Builder().code(302).addHeader("Location", elsewhere).build())
        server.enqueue(MockResponse.Builder().code(200).body("{}").build())

        assertEquals(
            listOf<Any>(answered(302, location = elsewhere), 1),
            listOf(fetch(ifNoneMatch = null).fields(), server.requestCount),
        )
    }

    // A fetch fails only when no answer could be read; every answer goes to the core.
    @Test
    fun `a server that cannot be reached fails`() {
        val url = server.url("/trinity-stack.json").toString()
        server.close()

        assertThrows(HostRejection.Rejected::class.java) {
            runBlocking { adapter.fetchStackDescriptor(StackFetchRequest(url = url, ifNoneMatch = null, maxBytes = 1_024u)) }
        }
    }

    // The core stops waiting for a fetch that takes too long. A blocked socket read ignores the coroutine's
    // cancellation, so without closing the connection the fetch would hold its thread until the server answered.
    @Test
    fun `a fetch the core gives up on ends at once`() {
        server.enqueue(MockResponse.Builder().code(200).body("{}").headersDelay(30, TimeUnit.SECONDS).build())

        val elapsed = measureTime {
            assertThrows(TimeoutCancellationException::class.java) {
                runBlocking { withTimeout(200.milliseconds) { adapter.fetchStackDescriptor(request(null, 1_024u)) } }
            }
        }

        assertTrue("the fetch took $elapsed to end", elapsed < 10.seconds)
    }

    // The bridge's default ignores the call, so an adapter that dropped it would leave the app's chain config as it
    // was until the next launch, with nothing failing.
    @Test
    fun `a changed chain config reaches the bridge`() {
        var changes = 0
        val adapter = StackCallbackAdapter(
            object : StackHostBridge {
                override fun stackChanged(status: StackStatus) {}

                override fun chainConfigChanged() {
                    changes++
                }
            },
        )

        adapter.chainConfigChanged()

        assertEquals(1, changes)
    }

    private fun fetch(ifNoneMatch: String?, maxBytes: UInt = 1_024u): StackFetchAnswer =
        runBlocking { adapter.fetchStackDescriptor(request(ifNoneMatch, maxBytes)) }

    // The generated record compares its body by reference, so tests compare the body's text.
    private fun StackFetchAnswer.fields() = listOf(status, etag, location, body.decodeToString())

    private fun answered(status: Int, etag: String? = null, location: String? = null, body: String = "") =
        listOf(status.toUShort(), etag, location, body)

    private fun request(ifNoneMatch: String?, maxBytes: UInt) =
        StackFetchRequest(url = server.url("/trinity-stack.json").toString(), ifNoneMatch = ifNoneMatch, maxBytes = maxBytes)

    private object IgnoredStatus : StackHostBridge {
        override fun stackChanged(status: StackStatus) {}
    }
}
