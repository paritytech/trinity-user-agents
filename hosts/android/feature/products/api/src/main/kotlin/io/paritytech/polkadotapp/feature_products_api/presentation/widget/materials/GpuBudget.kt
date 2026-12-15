package io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials

import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

internal class GpuBudget {
    private val frameTimes = ArrayDeque<Duration>()
    private var warmUpFrames = 0
    private var lastSample: Duration? = null

    fun timing(now: Duration): Boolean {
        if (warmUpFrames < WARM_UP_FRAMES) {
            warmUpFrames++
            return false
        }
        lastSample?.let { if (now - it < SAMPLE_INTERVAL) return false }
        lastSample = now
        return true
    }

    fun record(frameTime: Duration): Boolean {
        frameTimes.addLast(frameTime)
        if (frameTimes.size > WINDOW_SAMPLES) frameTimes.removeFirst()
        return frameTimes.size == WINDOW_SAMPLES && frameTimes.count { it > BUDGET } >= EXPENSIVE_SAMPLES
    }

    fun reset() {
        frameTimes.clear()
        warmUpFrames = 0
        lastSample = null
    }

    private companion object {
        const val WARM_UP_FRAMES = 5
        const val WINDOW_SAMPLES = 30
        const val EXPENSIVE_SAMPLES = 24
        val SAMPLE_INTERVAL = 100.milliseconds
        val BUDGET = 30.milliseconds
    }
}
