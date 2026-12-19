package io.paritytech.polkadotapp.common.domain.prompt

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/** A host screen a caller waits on, as [HostPrompts] drives it. [HostPrompt] implements it. */
interface Prompt {
    val isAnswered: Boolean

    /** Called by the screen once it holds this prompt. */
    fun markShown()

    /** Answers as a screen that goes away unanswered does. */
    fun dismiss()

    /** Answers as a screen that never appeared does. */
    fun dismissUnshown()

    /** False if the prompt was neither shown nor answered within [timeout]. */
    suspend fun awaitShown(timeout: Duration): Boolean

    suspend fun awaitAnswer()
}

/**
 * A prompt and the answer it gives. Each kind declares what a dismissed prompt answers, and what one that
 * never appeared answers when that differs. The first answer wins.
 */
open class HostPrompt<A>(private val dismissed: A, private val notShown: A = dismissed) : Prompt {
    private val answer = CompletableDeferred<A>()
    private val shown = CompletableDeferred<Unit>()

    override val isAnswered get() = answer.isCompleted

    override fun markShown() {
        shown.complete(Unit)
    }

    /** False if the prompt was already answered, so [value] was not taken. */
    fun answer(value: A): Boolean {
        shown.complete(Unit)
        return answer.complete(value)
    }

    override fun dismiss() {
        answer(dismissed)
    }

    override fun dismissUnshown() {
        answer(notShown)
    }

    override suspend fun awaitShown(timeout: Duration) = withTimeoutOrNull(timeout) { shown.await() } != null

    override suspend fun awaitAnswer() {
        answer.await()
    }

    suspend fun await(): A = answer.await()
}

/**
 * Shows one prompt of a kind at a time and waits for its answer. The screen reads its prompt from [current].
 *
 * A prompt whose screen does not open, or opens without taking it, answers as never shown, so its caller is
 * answered and the next prompt opens.
 */
abstract class HostPrompts<P : Prompt> {
    private val oneAtATime = Mutex()

    /**
     * The prompt the screen shows. A screen finding none (restored in a new process) or an answered one
     * (shown after its prompt ended) has nothing to ask.
     */
    @Volatile
    var current: P? = null
        private set

    protected abstract suspend fun open(prompt: P): Boolean

    protected open suspend fun close(prompt: P) = Unit

    /** Whether the screen may open for [prompt], once the one before it has closed. */
    protected open suspend fun canShow(prompt: P): Boolean = true

    /** Returns [prompt] once it is answered. */
    suspend fun <T : P> show(prompt: T): T = oneAtATime.withLock {
        if (!canShow(prompt)) return@withLock prompt.also { it.dismissUnshown() }
        current = prompt
        try {
            if (open(prompt) && prompt.awaitShown(SHOWN_TIMEOUT)) prompt.awaitAnswer() else prompt.dismissUnshown()
        } finally {
            prompt.dismiss()
            withContext(NonCancellable) { close(prompt) }
        }
        prompt
    }

    private companion object {
        val SHOWN_TIMEOUT = 10.seconds
    }
}
