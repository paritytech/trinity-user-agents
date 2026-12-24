package io.paritytech.polkadotapp.app.root.presentation.root.compose

import io.mockk.mockk
import io.mockk.verify
import io.mockk.verifyOrder
import org.junit.Test
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

class PageToneScheduleTest {
    private var now = Duration.ZERO
    private val post = mockk<(Duration) -> Unit>(relaxed = true)
    private val cancel = mockk<() -> Unit>(relaxed = true)
    private val schedule = PageToneSchedule(uptime = { now }, post = post, cancel = cancel)

    @Test
    fun `each draw pushes the sample 200 ms past the latest draw`() {
        schedule.request()
        now = 150.milliseconds
        schedule.request()

        verifyOrder {
            cancel()
            post(200.milliseconds)
            cancel()
            post(200.milliseconds)
        }
    }

    @Test
    fun `a page that keeps drawing is still sampled within a second`() {
        schedule.request()
        now = 999.milliseconds
        schedule.request()
        now = 1_000.milliseconds
        schedule.request()

        verify(exactly = 2) { post(200.milliseconds) }
    }

    @Test
    fun `a sample starts a new wait`() {
        schedule.request()
        now = 1_000.milliseconds
        schedule.onSampled(foundPage = true)
        schedule.request()

        verify(exactly = 2) { post(200.milliseconds) }
    }

    @Test
    fun `draws with no page under the bar sample nothing once the bar has gone back to the app theme`() {
        schedule.onSampled(foundPage = false)
        schedule.onDraw(pageUnderBar = { false })

        verify(exactly = 0) { post(any()) }
    }

    @Test
    fun `the first draw after a page leaves still samples so the bar can go back to the app theme`() {
        schedule.onSampled(foundPage = true)
        schedule.onDraw(pageUnderBar = { false })

        verify(exactly = 1) { post(200.milliseconds) }
    }

    @Test
    fun `a page appearing under the bar is sampled`() {
        schedule.onSampled(foundPage = false)
        schedule.onDraw(pageUnderBar = { true })

        verify(exactly = 1) { post(200.milliseconds) }
    }
}
