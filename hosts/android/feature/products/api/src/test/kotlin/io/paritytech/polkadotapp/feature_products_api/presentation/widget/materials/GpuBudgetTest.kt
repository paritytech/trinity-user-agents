package io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials

import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

class GpuBudgetTest {
    @Test
    fun `cold frames followed by inexpensive sustained frames stay enabled`() {
        val budget = GpuBudget()
        val frames = listOf(200.7, 114.7, 90.0, 60.0, 40.0) + List(60) { 7.0 }

        assertEquals(List(frames.size) { false }, verdicts(budget, frames))
    }

    @Test
    fun `sustained expensive frames are detected after warm up and a full window`() {
        val budget = GpuBudget()
        val frames = List(5) { 100.0 } + List(30) { 31.0 }

        assertEquals(List(34) { false } + true, verdicts(budget, frames))
    }

    @Test
    fun `expensive frames are detected after an inexpensive window`() {
        val budget = GpuBudget()
        verdicts(budget, List(35) { 7.0 })

        assertEquals(List(23) { false } + true, verdicts(budget, List(24) { 40.0 }, start = 3_500.milliseconds))
    }

    @Test
    fun `a full window needs at least twenty four expensive samples`() {
        val below = List(5) { 100.0 } + List(7) { 7.0 } + List(23) { 40.0 }
        val atLimit = List(5) { 100.0 } + List(6) { 7.0 } + List(24) { 40.0 }

        assertEquals(listOf(false, true), listOf(verdicts(GpuBudget(), below).last(), verdicts(GpuBudget(), atLimit).last()))
    }

    @Test
    fun `isolated spikes do not disable a node`() {
        val budget = GpuBudget()
        val frames = List(125) { if (it % 10 == 0) 200.0 else 7.0 }

        assertEquals(List(frames.size) { false }, verdicts(budget, frames))
    }

    @Test
    fun `exactly the budget remains enabled`() {
        val budget = GpuBudget()

        assertEquals(List(65) { false }, verdicts(budget, List(65) { 30.0 }))
    }

    @Test
    fun `changed layers restart the warm up and sampling window`() {
        val budget = GpuBudget()
        verdicts(budget, List(34) { 40.0 })
        budget.reset()

        assertEquals(List(34) { false } + true, verdicts(budget, List(35) { 40.0 }, start = 3_400.milliseconds))
    }

    @Test
    fun `sampling does not time every display frame`() {
        val budget = GpuBudget()
        repeat(5) { budget.timing(it.milliseconds) }

        assertEquals(listOf(true, false, false, true), listOf(5, 6, 104, 105).map { budget.timing(it.milliseconds) })
    }

    private fun verdicts(budget: GpuBudget, frames: List<Double>, start: Duration = Duration.ZERO): List<Boolean> =
        frames.mapIndexed { index, millis ->
            if (budget.timing(start + (index * 100).milliseconds)) budget.record(millis.milliseconds) else false
        }
}
