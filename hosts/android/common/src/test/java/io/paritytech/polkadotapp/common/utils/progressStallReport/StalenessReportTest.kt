package io.paritytech.polkadotapp.common.utils.progressStallReport

import io.mockk.mockk
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

class StalenessReportTest {
    private val region: StallableRegion = mockk()

    @Test
    fun `a region running past the budget stalls the report`() = runTest {
        val report = StalenessReport(backgroundScope)

        report.startRegion(region)
        advancePast(DEFAULT_REVEAL_AFTER)

        assertTrue(report.isStalled)
    }

    @Test
    fun `a region ending within the budget never stalls the report`() = runTest {
        val report = StalenessReport(backgroundScope)

        val handle = report.startRegion(region)
        advanceTimeBy(DEFAULT_REVEAL_AFTER - 1.milliseconds)
        handle.end()
        advancePast(DEFAULT_REVEAL_AFTER)

        assertFalse(report.isStalled)
    }

    @Test
    fun `ending the stalled region clears the stall`() = runTest {
        val report = StalenessReport(backgroundScope)

        val handle = report.startRegion(region)
        advancePast(DEFAULT_REVEAL_AFTER)
        handle.end()

        assertFalse(report.isStalled)
    }

    private fun TestScope.advancePast(duration: Duration) {
        advanceTimeBy(duration)
        runCurrent()
    }
}
