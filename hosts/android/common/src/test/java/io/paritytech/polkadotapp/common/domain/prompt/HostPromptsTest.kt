package io.paritytech.polkadotapp.common.domain.prompt

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Duration.Companion.seconds

@OptIn(ExperimentalCoroutinesApi::class)
class HostPromptsTest {
    private class Question(val text: String) : HostPrompt<String>(dismissed = "dismissed", notShown = "not shown")

    /** Records what the prompts asked the navigation to do. */
    private class RecordingPrompts : HostPrompts<Question>() {
        val events = mutableListOf<String>()
        var opens = true
        var shows = true

        override suspend fun open(prompt: Question): Boolean {
            events += "open:${prompt.text}"
            return opens
        }

        override suspend fun close(prompt: Question) {
            events += "close:${prompt.text}"
        }

        override suspend fun canShow(prompt: Question) = shows
    }

    private fun RecordingPrompts.shown() = checkNotNull(current).also { it.markShown() }

    private suspend fun RecordingPrompts.ask(text: String) = show(Question(text))

    @Test
    fun `the screen's first answer is the one the caller gets, and its screen closes`() = runTest {
        val prompts = RecordingPrompts()
        val asked = async(start = CoroutineStart.UNDISPATCHED) { prompts.ask("first").await() }
        val prompt = prompts.shown()
        prompt.answer("picked")
        prompt.answer("too late")

        assertEquals("picked", asked.await())
        assertEquals(listOf("open:first", "close:first"), prompts.events)
    }

    @Test
    fun `a screen that opens but never takes its prompt answers as not shown`() = runTest {
        val prompts = RecordingPrompts()

        assertEquals("not shown", prompts.ask("first").await())
        assertEquals(10.seconds.inWholeMilliseconds, currentTime)
        assertEquals(listOf("open:first", "close:first"), prompts.events)
    }

    @Test
    fun `a screen that cannot open answers at once and the next one still opens`() = runTest {
        val prompts = RecordingPrompts().apply { opens = false }

        assertEquals("not shown", prompts.ask("first").await())
        assertEquals(0L, currentTime)

        prompts.opens = true
        val next = async(start = CoroutineStart.UNDISPATCHED) { prompts.ask("second").await() }
        prompts.shown().answer("picked")

        assertEquals("picked", next.await())
        assertEquals(listOf("open:first", "close:first", "open:second", "close:second"), prompts.events)
    }

    @Test
    fun `a prompt that may not show answers as not shown without opening`() = runTest {
        val prompts = RecordingPrompts().apply { shows = false }

        assertEquals("not shown", prompts.ask("first").await())
        assertEquals(emptyList<String>(), prompts.events)
    }

    @Test
    fun `a screen that goes away unanswered answers as dismissed`() = runTest {
        val prompts = RecordingPrompts()
        val asked = async(start = CoroutineStart.UNDISPATCHED) { prompts.ask("first").await() }
        prompts.shown().dismiss()

        assertEquals("dismissed", asked.await())
    }

    @Test
    fun `a cancelled prompt closes its screen and lets the next one open`() = runTest {
        val prompts = RecordingPrompts()
        val first = Question("first")
        val asked = async(start = CoroutineStart.UNDISPATCHED) { prompts.show(first) }
        prompts.shown()
        asked.cancel()
        advanceUntilIdle()

        val next = async(start = CoroutineStart.UNDISPATCHED) { prompts.ask("second").await() }
        prompts.shown().answer("picked")

        assertEquals("picked", next.await())
        assertEquals(listOf("open:first", "close:first", "open:second", "close:second"), prompts.events)
        assertTrue(asked.isCancelled)
        assertTrue(first.isAnswered)
    }
}
