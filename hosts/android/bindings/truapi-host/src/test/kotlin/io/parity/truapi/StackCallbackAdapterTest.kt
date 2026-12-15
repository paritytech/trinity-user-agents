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
import uniffi.truapi.StackFetchRequest
import uniffi.truapi.StackFetchResponse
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
    fun `a document comes with the ETag the next fetch sends back`() {
        server.enqueue(MockResponse.Builder().code(200).addHeader("ETag", "\"7\"").body("{}").build())

        val response = fetch(ifNoneMatch = null) as StackFetchResponse.Document

        assertEquals(
            listOf("{}", "\"7\"", null),
            listOf(response.bytes.decodeToString(), response.etag, server.takeRequest().headers["If-None-Match"]),
        )
    }

    @Test
    fun `an unchanged descriptor costs no body`() {
        server.enqueue(MockResponse.Builder().code(304).build())

        val response = fetch(ifNoneMatch = "\"7\"")

        assertEquals(
            listOf<Any?>(StackFetchResponse.NotModified, "\"7\""),
            listOf(response, server.takeRequest().headers["If-None-Match"]),
        )
    }

    // The core takes a 304 as the server vouching for the copy it holds, which only the ETag sent with the request
    // names.
    @Test
    fun `a not modified nobody asked for fails`() {
        server.enqueue(MockResponse.Builder().code(304).build())

        assertEquals("the server answered HTTP 304", rejection { fetch(ifNoneMatch = null) })
    }

    @Test
    fun `a body past the limit fails`() {
        server.enqueue(MockResponse.Builder().code(200).body("abcd").build())
        server.enqueue(MockResponse.Builder().code(200).body("abcd").build())

        val atTheLimit = fetch(ifNoneMatch = null, maxBytes = 4u) as StackFetchResponse.Document

        assertEquals(
            listOf("abcd", "the body is larger than 3 bytes"),
            listOf(atTheLimit.bytes.decodeToString(), rejection { fetch(ifNoneMatch = null, maxBytes = 3u) }),
        )
    }

    @Test
    fun `another status fails with its code`() {
        server.enqueue(MockResponse.Builder().code(503).build())

        assertEquals("the server answered HTTP 503", rejection { fetch(ifNoneMatch = null) })
    }

    // The descriptor's URL rules cover only the URL in the stack's link.
    @Test
    fun `a redirect is not followed`() {
        server.enqueue(MockResponse.Builder().code(302).addHeader("Location", server.url("/elsewhere")).build())
        server.enqueue(MockResponse.Builder().code(200).body("{}").build())

        assertEquals(
            listOf<Any>("the server answered HTTP 302", 1),
            listOf(rejection { fetch(ifNoneMatch = null) }, server.requestCount),
        )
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

    private fun fetch(ifNoneMatch: String?, maxBytes: UInt = 1_024u): StackFetchResponse =
        runBlocking { adapter.fetchStackDescriptor(request(ifNoneMatch, maxBytes)) }

    private fun request(ifNoneMatch: String?, maxBytes: UInt) =
        StackFetchRequest(url = server.url("/trinity-stack.json").toString(), ifNoneMatch = ifNoneMatch, maxBytes = maxBytes)

    private fun rejection(fetch: () -> Unit): String = assertThrows(HostRejection.Rejected::class.java, fetch).reason

    private object IgnoredStatus : StackHostBridge {
        override fun stackChanged(status: StackStatus) {}
    }
}
