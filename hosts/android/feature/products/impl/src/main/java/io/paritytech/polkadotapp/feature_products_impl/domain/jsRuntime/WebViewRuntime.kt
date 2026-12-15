package io.paritytech.polkadotapp.feature_products_impl.domain.jsRuntime

import android.os.Handler
import android.os.Looper
import io.paritytech.polkadotapp.common.utils.evaluateJavascript
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_products_impl.domain.jsEngine.webView.WebViewJsBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.WebViewProvider
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import timber.log.Timber
import java.util.UUID

/**
 * [JsRuntime] implementation backed by a [WebViewProvider].
 *
 * Each instance is 1:1 with a [WebViewProvider]. For the future QuickJS pooling,
 * a different [JsRuntime] implementation would be used instead.
 */
class WebViewRuntime(
    private val webViewProvider: WebViewProvider,
) : JsRuntime {
    private val _state = MutableStateFlow<RuntimeState>(RuntimeState.NotInitialized)
    override val state: StateFlow<RuntimeState> = _state

    private val jsBridge = WebViewJsBridge()
    private var initialized = false

    override suspend fun initialize() {
        if (initialized) return

        try {
            jsBridge.registerFunction("__initial_theme_delivered__") {
                webViewProvider.onInitialThemeDelivered()
                ""
            }
            webViewProvider.addOnPageFinishedListener {
                _state.value = RuntimeState.Ready
            }
            webViewProvider.addOnWebViewDestroyedListener {
                _state.value = RuntimeState.Error("Render process gone")
            }

            webViewProvider.addWebViewSetup {
                it.addJavascriptInterface(jsBridge, "Android")
            }

            initialized = true
        } catch (e: Exception) {
            Timber.e(e, "WebViewRuntime: initialization failed")
            _state.value = RuntimeState.Error(e.message ?: "Unknown error")
        }
    }

    override suspend fun loadInitialPage() {
        check(initialized) { "Runtime must be initialized before loading initial page" }
        webViewProvider.loadInitialContent()
    }

    override suspend fun evaluate(js: String): Result<String> {
        if (!initialized) return Result.failure(IllegalStateException("Runtime not initialized"))

        return runCatching {
            val result = webViewProvider.accessWebView { it.evaluateJavascript(js) }
            parseJsResult(result)
        }
    }

    override suspend fun loadEntryModule(srcPath: String): Result<Unit> {
        if (!initialized) return Result.failure(IllegalStateException("Runtime not initialized"))

        val loaded = CompletableDeferred<Unit>()
        val callback = "worker-module-${UUID.randomUUID()}"
        jsBridge.registerFunction(callback) { error ->
            if (error.isEmpty()) loaded.complete(Unit) else loaded.completeExceptionally(IllegalStateException(error))
            ""
        }

        return try {
            runCancellableCatching {
                val injector = """
                    (function() {
                        const script = document.createElement('script');
                        script.type = 'module';
                        script.src = ${srcPath.toJsStringLiteral()};
                        const finish = error => {
                            script.onload = script.onerror = null;
                            window.removeEventListener("error", failed);
                            Android.call("$callback", error);
                        };
                        const failed = ({ filename, message }) => {
                            if (filename !== script.src) {
                                if (!filename || filename === document.URL || !filename.startsWith(location.origin + "/")) return;
                                if (Array.from(document.scripts).some(other => other.src === filename)) return;
                            }
                            finish(message || "Worker module failed");
                        };
                        window.addEventListener("error", failed);
                        script.onerror = () => finish("Could not load worker module");
                        script.onload = () => finish("");
                        document.head.appendChild(script);
                    })();
                """.trimIndent()
                webViewProvider.accessWebView { it.evaluateJavascript(injector) }
                loaded.await()
            }
        } finally {
            jsBridge.unregisterFunction(callback)
        }
    }

    override suspend fun waitForReady() {
        state.first { it == RuntimeState.Ready }
    }

    override fun dispose() {
        if (initialized) {
            webViewProvider.getWebViewOrNull()?.let { view ->
                val main = Looper.getMainLooper()
                if (Looper.myLooper() == main) view.destroy() else Handler(main).post { view.destroy() }
            }
        }
        _state.value = RuntimeState.Error("Disposed")
    }

    private fun parseJsResult(result: String?): String {
        return when {
            result == null || result == "null" -> ""
            result.startsWith("\"") && result.endsWith("\"") -> {
                result.drop(1).dropLast(1)
                    .replace("\\\"", "\"")
                    .replace("\\n", "\n")
                    .replace("\\\\", "\\")
            }
            else -> result
        }
    }
}
