package io.paritytech.polkadotapp.feature_products_api.presentation.spaHost

import android.content.Context
import android.os.Build
import android.view.ViewGroup
import android.view.WindowInsets
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.graphics.Insets
import androidx.core.view.DisplayCutoutCompat
import androidx.core.view.WindowInsetsCompat

/**
 * Renders a WebView owned elsewhere (the runtime holds its lifecycle — this only displays it).
 *
 * The factory runs once, so the WebView is swapped in `update` and detached from its previous
 * parent first — otherwise switching the hosted product would leave the wrong one on screen.
 *
 * @param safeArea what the page reads from `env(safe-area-inset-*)`, in pixels, for a WebView that fills the
 * screen. `null` leaves the window insets as the system reports them.
 */
@Composable
fun ProductWebViewHost(modifier: Modifier = Modifier, webView: WebView?, safeArea: ProductSafeArea?) {
    AndroidView(
        modifier = modifier,
        factory = { context -> SafeAreaFrameLayout(context) },
        update = { host ->
            host.safeArea = safeArea
            if (host.getChildAt(0) !== webView) {
                host.removeAllViews()
                webView?.let {
                    (it.parent as? ViewGroup)?.removeView(it)
                    host.addView(it)
                    host.requestApplyInsets()
                }
            }
        },
    )
}

private class SafeAreaFrameLayout(context: Context) : FrameLayout(context) {
    var safeArea: ProductSafeArea? = null
        set(value) {
            if (field != value) {
                field = value
                requestApplyInsets()
            }
        }

    override fun dispatchApplyWindowInsets(insets: WindowInsets): WindowInsets {
        val safeArea = safeArea
        if (safeArea == null) {
            return super.dispatchApplyWindowInsets(insets)
        }
        val incoming = WindowInsetsCompat.toWindowInsetsCompat(insets, this)
        val forWebView = webViewInsets(incoming.toWebViewWindowInsets(), safeArea)
        val childInsets = WindowInsetsCompat.Builder(incoming)
            .setInsets(WindowInsetsCompat.Type.statusBars(), forWebView.statusBars.toInsets())
            .setInsets(WindowInsetsCompat.Type.navigationBars(), forWebView.navigationBarsKeepingKeyboard().toInsets())
            .setInsets(WindowInsetsCompat.Type.captionBar(), forWebView.captionBar.toInsets())
            .setInsets(WindowInsetsCompat.Type.displayCutout(), forWebView.displayCutout.toInsets())
            .setDisplayCutout(DisplayCutoutCompat(forWebView.displayCutout.toInsets(), null, null, null, null, Insets.NONE))
            .build()
            .toWindowInsets()
        if (childInsets != null) {
            for (index in 0 until childCount) {
                getChildAt(index).dispatchApplyWindowInsets(childInsets)
            }
        }
        return insets
    }
}

// Before API 30 the keyboard height lives only in the system window insets, which the builder
// rebuilds from the bar insets, so the bottom bar has to carry it.
private fun WebViewWindowInsets.navigationBarsKeepingKeyboard() =
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
        navigationBars.copy(bottom = maxOf(navigationBars.bottom, ime.bottom))
    } else {
        navigationBars
    }

private fun WindowInsetsCompat.toWebViewWindowInsets() = WebViewWindowInsets(
    statusBars = getInsets(WindowInsetsCompat.Type.statusBars()).toEdges(),
    navigationBars = getInsets(WindowInsetsCompat.Type.navigationBars()).toEdges(),
    captionBar = getInsets(WindowInsetsCompat.Type.captionBar()).toEdges(),
    displayCutout = getInsets(WindowInsetsCompat.Type.displayCutout()).toEdges(),
    ime = getInsets(WindowInsetsCompat.Type.ime()).toEdges(),
)

private fun Insets.toEdges() = WindowEdges(left = left, top = top, right = right, bottom = bottom)

private fun WindowEdges.toInsets() = Insets.of(left, top, right, bottom)
