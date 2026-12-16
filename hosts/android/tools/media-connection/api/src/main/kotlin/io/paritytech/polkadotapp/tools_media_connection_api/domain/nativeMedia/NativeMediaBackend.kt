package io.paritytech.polkadotapp.tools_media_connection_api.domain.nativeMedia

import android.webkit.WebView
import uniffi.truapi.NativeMediaCallbacks

/** Runs the calls of one product execution, including a worker execution that has no view. */
interface NativeMediaBackend : NativeMediaCallbacks, AutoCloseable {
    val hasLiveCall: Boolean

    /** Draws the pictures of the calls around [webView], in place of any view attached before. */
    fun attach(webView: WebView)

    fun viewportChanged()

    /** Ends every call at once, leaving the backend able to serve the page that connects next. */
    fun endRuntimes()
}
