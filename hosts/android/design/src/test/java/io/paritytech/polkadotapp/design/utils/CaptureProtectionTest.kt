package io.paritytech.polkadotapp.design.utils

import android.view.WindowManager
import org.junit.Test
import org.mockito.Mockito.times
import org.mockito.Mockito.verify

class CaptureProtectionTest {
    private val window = WindowWithTags().window

    @Test
    fun `adds and clears the secure flag when a sensitive screen hides from capture`() {
        window.retainSensitiveProtections(hideFromCapture = true)
        window.releaseSensitiveProtections(hideFromCapture = true)

        verifySecureFlagAdded(count = 1)
        verifySecureFlagCleared(count = 1)
    }

    @Test
    fun `leaves the secure flag alone when a sensitive screen does not hide from capture`() {
        window.retainSensitiveProtections(hideFromCapture = false)
        window.releaseSensitiveProtections(hideFromCapture = false)

        verifySecureFlagAdded(count = 0)
        verifySecureFlagCleared(count = 0)
    }

    @Test
    fun `keeps the secure flag when another protected screen is still shown`() {
        window.retainCaptureProtection()
        window.retainCaptureProtection()
        window.releaseCaptureProtection()

        verifySecureFlagCleared(count = 0)
    }

    @Test
    fun `adds and clears the secure flag when overlays are hidden on the same window`() {
        window.retainOverlayHiding()
        window.retainCaptureProtection()
        window.releaseOverlayHiding()
        window.releaseCaptureProtection()

        verifySecureFlagAdded(count = 1)
        verifySecureFlagCleared(count = 1)
    }

    @Test
    fun `does not hide overlays when the platform is older than Android 12`() {
        window.retainSensitiveProtections(hideFromCapture = true)

        verifyOverlaysHidden(count = 0)
    }

    private fun verifySecureFlagAdded(count: Int) {
        verify(window, times(count)).addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }

    private fun verifySecureFlagCleared(count: Int) {
        verify(window, times(count)).clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }

    private fun verifyOverlaysHidden(count: Int) {
        verify(window, times(count)).setHideOverlayWindows(true)
    }
}
