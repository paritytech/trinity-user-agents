package io.paritytech.polkadotapp.design.utils

import org.junit.Test
import org.mockito.Mockito.times
import org.mockito.Mockito.verify

class OverlayHidingTest {
    private val window = WindowWithTags().window

    @Test
    fun `hides overlays when the first screen on a window is added`() {
        window.retainOverlayHiding()

        verifyOverlaysHidden(count = 1)
    }

    @Test
    fun `does not hide overlays again when a second screen is added`() {
        window.retainOverlayHiding()
        window.retainOverlayHiding()

        verifyOverlaysHidden(count = 1)
    }

    @Test
    fun `keeps overlays hidden when one of two screens is removed`() {
        window.retainOverlayHiding()
        window.retainOverlayHiding()
        window.releaseOverlayHiding()

        verifyOverlaysShown(count = 0)
    }

    @Test
    fun `shows overlays when the last of two screens is removed`() {
        window.retainOverlayHiding()
        window.retainOverlayHiding()
        window.releaseOverlayHiding()
        window.releaseOverlayHiding()

        verifyOverlaysShown(count = 1)
    }

    @Test
    fun `hides overlays again when a screen is added after the last one was removed`() {
        window.retainOverlayHiding()
        window.releaseOverlayHiding()
        window.retainOverlayHiding()

        verifyOverlaysHidden(count = 2)
    }

    private fun verifyOverlaysHidden(count: Int) {
        verify(window, times(count)).setHideOverlayWindows(true)
    }

    private fun verifyOverlaysShown(count: Int) {
        verify(window, times(count)).setHideOverlayWindows(false)
    }
}
