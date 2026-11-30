package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class TrUAPIPromptsTest {
    /** Records what the prompt asked the navigation to do. */
    private class RecordingPrompts : TrUAPIPrompts<String, String>(unanswered = "dismissed") {
        val events = mutableListOf<String>()
        var opens = true
        override suspend fun open(): Boolean {
            events += "open"
            return opens
        }
        override suspend fun close() {
            events += "close"
        }
    }

    private fun RecordingPrompts.shown() = checkNotNull(current).also { it.markShown() }

    @Test
    fun `the screen's first answer is the one the core gets`() = runTest {
        val prompts = RecordingPrompts()
        val asked = async(start = CoroutineStart.UNDISPATCHED) { prompts.ask("question") }
        val prompt = prompts.shown()
        prompt.answer("picked")
        prompt.answer("too late")

        assertEquals("picked", asked.await())
        assertEquals(listOf("open"), prompts.events)
    }

    @Test
    fun `a screen that never appears fails the call instead of holding the core`() = runTest {
        // The user dismissed nothing, so the product hears of a host failure.
        val prompts = RecordingPrompts()

        assertTrue(runCatching { prompts.ask("question") }.isFailure)
        assertEquals(listOf("open", "close"), prompts.events)
    }

    @Test
    fun `a screen that cannot open fails the call at once and the next one still opens`() = runTest {
        val prompts = RecordingPrompts().apply { opens = false }

        assertTrue(runCatching { prompts.ask("first") }.isFailure)
        assertEquals(0L, currentTime)

        prompts.opens = true
        val next = async(start = CoroutineStart.UNDISPATCHED) { prompts.ask("second") }
        prompts.shown().answer("picked")

        assertEquals("picked", next.await())
        assertEquals(listOf("open", "close", "open"), prompts.events)
    }

    @Test
    fun `a cancelled prompt closes its screen and lets the next one open`() = runTest {
        // The product withdrew the call, so nothing may stay on screen for it.
        val prompts = RecordingPrompts()
        val asked = async(start = CoroutineStart.UNDISPATCHED) { prompts.ask("first") }
        prompts.shown()
        asked.cancel()
        advanceUntilIdle()

        val next = async(start = CoroutineStart.UNDISPATCHED) { prompts.ask("second") }
        prompts.shown().answer("picked")

        assertEquals("picked", next.await())
        assertEquals(listOf("open", "close", "open"), prompts.events)
        assertTrue(asked.isCancelled)
    }
}
