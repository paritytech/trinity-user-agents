package io.paritytech.polkadotapp.design.components.docklet

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DockletAutoHideBlockersTest {
    @Test
    fun `auto-hide turned off in settings blocks it`() {
        assertTrue(blockers(enabled = false).blocked)
    }

    @Test
    fun `the settings tab holds the auto-hide so its taps never hide the dock, but lets the introduction through`() {
        val onSettings = blockers(settingsOpen = true)

        assertTrue(onSettings.blocked)
        assertFalse(onSettings.blocksIntroduction)
    }

    @Test
    fun `talkback holds the introduction too`() {
        assertTrue(blockers(touchExploration = true).blocksIntroduction)
    }

    private fun blockers(enabled: Boolean = true, settingsOpen: Boolean = false, touchExploration: Boolean = false) = DockletAutoHideBlockers(
        enabled = enabled,
        settingsOpen = settingsOpen,
        shownAtRest = true,
        searchOpen = false,
        keyboardUp = false,
        tipShown = false,
        panelExpanded = false,
        touchExploration = touchExploration,
        resumed = true,
    )
}
