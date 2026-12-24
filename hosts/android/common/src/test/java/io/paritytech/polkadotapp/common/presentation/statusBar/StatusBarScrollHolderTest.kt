package io.paritytech.polkadotapp.common.presentation.statusBar

import androidx.compose.foundation.gestures.ScrollableState
import io.mockk.every
import io.mockk.mockk
import org.junit.Assert.assertEquals
import org.junit.Test

class StatusBarScrollHolderTest {
    private val holder = StatusBarScrollHolder()

    private val scrolledList = list(canScrollBackward = true)
    private val listAtRest = list(canScrollBackward = false)

    @Test
    fun `no shown list leaves the bar clear`() {
        assertEquals(StatusBarScrollState(contentUnderBar = false), holder.state)
    }

    @Test
    fun `a scrolled list puts content under the bar`() {
        holder.onListShown(scrolledList)

        assertEquals(StatusBarScrollState(contentUnderBar = true), holder.state)
    }

    @Test
    fun `only the topmost list decides`() {
        holder.onListShown(scrolledList)
        holder.onListShown(listAtRest)

        assertEquals(StatusBarScrollState(contentUnderBar = false), holder.state)
    }

    @Test
    fun `removing the top list hands the bar back to the list beneath`() {
        holder.onListShown(scrolledList)
        holder.onListShown(listAtRest)

        holder.onListGone(listAtRest)

        assertEquals(StatusBarScrollState(contentUnderBar = true), holder.state)
    }

    private fun list(canScrollBackward: Boolean) = mockk<ScrollableState> {
        every { this@mockk.canScrollBackward } returns canScrollBackward
    }
}
