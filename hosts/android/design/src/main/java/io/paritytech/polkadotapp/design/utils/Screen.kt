package io.paritytech.polkadotapp.design.utils

import android.content.pm.ActivityInfo
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import androidx.activity.compose.LocalActivity
import androidx.annotation.IdRes
import androidx.annotation.RequiresApi
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.platform.LocalView
import io.paritytech.polkadotapp.design.BuildConfig
import io.paritytech.polkadotapp.design.R
import timber.log.Timber

@Composable
fun KeepScreenOn() {
    val currentView = LocalView.current

    DisposableEffect(Unit) {
        val originalState = currentView.keepScreenOn

        currentView.keepScreenOn = true

        onDispose {
            currentView.keepScreenOn = originalState
        }
    }
}

@Composable
fun LockScreenOrientation() {
    LocalActivity.current?.let { activity ->
        DisposableEffect(Unit) {
            val originalOrientation = activity.requestedOrientation

            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LOCKED

            onDispose {
                activity.requestedOrientation = originalOrientation
            }
        }
    }
}

private const val UNPROTECTED_SCREEN_MESSAGE = "LocalView parent is not a ViewGroup, the screen is not protected"
private const val UNPROTECTED_CAPTURE_MESSAGE = "No activity window, the screen is not protected from capture"

@Composable
fun SensitiveScreenEffect(hideFromCapture: Boolean = false) {
    // AndroidComposeView never runs onFilterTouchEventForSecurity, so the flag goes on the view above it.
    val hostView = LocalView.current.parent as? ViewGroup

    if (hostView == null) {
        ReportUnprotectedScreenEffect(UNPROTECTED_SCREEN_MESSAGE)
    } else {
        DisposableEffect(hostView) {
            val originalFilter = hostView.filterTouchesWhenObscured
            val originalDelegate = hostView.accessibilityDelegate

            hostView.filterTouchesWhenObscured = true
            hostView.accessibilityDelegate = SensitiveEventsAccessibilityDelegate

            onDispose {
                hostView.filterTouchesWhenObscured = originalFilter
                hostView.accessibilityDelegate = originalDelegate
            }
        }
    }

    val window = LocalActivity.current?.window

    if (window == null) {
        if (hideFromCapture) ReportUnprotectedScreenEffect(UNPROTECTED_CAPTURE_MESSAGE)
    } else {
        DisposableEffect(window, hideFromCapture) {
            window.retainSensitiveProtections(hideFromCapture)

            onDispose {
                window.releaseSensitiveProtections(hideFromCapture)
            }
        }
    }
}

@Composable
private fun ReportUnprotectedScreenEffect(message: String) {
    LaunchedEffect(Unit) {
        if (BuildConfig.DEBUG) error(message) else Timber.e(message)
    }
}

internal fun Window.retainSensitiveProtections(hideFromCapture: Boolean) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) retainOverlayHiding()
    if (hideFromCapture) retainCaptureProtection()
}

internal fun Window.releaseSensitiveProtections(hideFromCapture: Boolean) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) releaseOverlayHiding()
    if (hideFromCapture) releaseCaptureProtection()
}

@RequiresApi(Build.VERSION_CODES.S)
internal fun Window.retainOverlayHiding() = retain(R.id.overlay_hiding_count) { setHideOverlayWindows(true) }

@RequiresApi(Build.VERSION_CODES.S)
internal fun Window.releaseOverlayHiding() = release(R.id.overlay_hiding_count) { setHideOverlayWindows(false) }

internal fun Window.retainCaptureProtection() =
    retain(R.id.capture_protection_count) { addFlags(WindowManager.LayoutParams.FLAG_SECURE) }

internal fun Window.releaseCaptureProtection() =
    release(R.id.capture_protection_count) { clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }

// Fragments share the activity window, so restoring a saved value would clear it under the next screen.
private inline fun Window.retain(@IdRes countTag: Int, onFirst: () -> Unit) {
    val count = decorView.getTag(countTag) as? Int ?: 0
    if (count == 0) {
        onFirst()
    }
    decorView.setTag(countTag, count + 1)
}

private inline fun Window.release(@IdRes countTag: Int, onLast: () -> Unit) {
    val count = decorView.getTag(countTag) as Int - 1
    if (count == 0) {
        onLast()
    }
    decorView.setTag(countTag, count)
}

private object SensitiveEventsAccessibilityDelegate : View.AccessibilityDelegate() {
    override fun onRequestSendAccessibilityEvent(host: ViewGroup, child: View, event: AccessibilityEvent): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            event.isAccessibilityDataSensitive = true
        }

        return super.onRequestSendAccessibilityEvent(host, child, event)
    }
}
