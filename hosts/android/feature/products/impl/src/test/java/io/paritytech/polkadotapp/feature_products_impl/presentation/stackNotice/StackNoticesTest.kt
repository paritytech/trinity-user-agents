package io.paritytech.polkadotapp.feature_products_impl.presentation.stackNotice

import dagger.Lazy
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.StackNotice
import uniffi.truapi.StackNoticeAudience
import uniffi.truapi.StackNoticeTracker
import uniffi.truapi.StackRefreshOutcome
import uniffi.truapi.StackStatus

class StackNoticesTest {
    private val tracker = StackNoticeTracker(StackNoticeAudience.TESTERS)
    private val notices = StackNotices(Lazy { tracker })

    // The banner follows the stack: it shows a state while the core reports it and goes once the state clears.
    @Test
    fun `the banner shows what the latest status needs the user to know`() {
        val shown = shownAfter(status(stale = true), status(stale = true, restartRequired = true), status())

        assertEquals(listOf(StackNotice.Stale, StackNotice.RestartRequired, null), shown)
    }

    // The core reports a status whenever any part of it changes, so a notice the user closed would otherwise come
    // back with the next fetch, or the next time the copy goes stale.
    @Test
    fun `a notice the user closed stays closed while the stack keeps reporting it`() {
        notices.update(status(stale = true))

        notices.close(StackNotice.Stale)
        val shown = shownAfter(
            status(stale = true, lastRefresh = StackRefreshOutcome.Unreachable("offline")),
            status(),
            status(stale = true),
        )

        assertEquals(listOf(null, null, null), shown)
    }

    // The app builds StackNotices on the main thread at start, and making the tracker loads the core there.
    @Test
    fun `the tracker is made with the first status`() {
        var made = 0
        val notices = StackNotices(
            Lazy {
                made++
                tracker
            },
        )
        val madeBeforeStatus = made

        notices.update(status())

        assertEquals(listOf(0, 1), listOf(madeBeforeStatus, made))
    }

    private fun shownAfter(vararg statuses: StackStatus) = statuses.map { status ->
        notices.update(status)
        notices.shown.value
    }

    private fun status(
        stale: Boolean = false,
        restartRequired: Boolean = false,
        lastRefresh: StackRefreshOutcome? = null,
    ) = StackStatus(
        descriptor = "{}",
        generation = "1",
        stale = stale,
        expired = false,
        restartRequired = restartRequired,
        lastRefresh = lastRefresh,
        mismatches = emptyList(),
    )
}
